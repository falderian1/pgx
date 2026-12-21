use crate::theme::Theme;
use pgx_db::{grid, result::ResultSet};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};
use std::collections::HashSet;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Debug, Clone)]
pub struct GridState {
    pub row: usize,
    pub col: usize,
    pub top: usize,
    pub widths: Vec<usize>,
    pub sort: Option<(usize, bool)>,
    pub zebra: bool,
    pub show_rownums: bool,
    pub row_digits: usize,
    pub filter_only: bool,
    pub query: String,
    pub hidden_columns: HashSet<usize>,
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
            show_rownums: false,
            row_digits: 1,
            filter_only: false,
            query: String::new(),
            hidden_columns: HashSet::new(),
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
        self.hidden_columns.retain(|index| *index < columns);
    }

    /// Size every column from its header and loaded cell text.
    pub fn fit_widths(&mut self, set: &ResultSet) {
        self.widths = auto_fit_widths(set);
        self.hidden_columns
            .retain(|index| *index < set.columns.len());
    }

    pub fn toggle_column_hidden(&mut self, index: usize, columns: usize) {
        if self.hidden_columns.contains(&index) {
            self.hidden_columns.remove(&index);
        } else if index < columns && self.hidden_columns.len() + 1 < columns {
            self.hidden_columns.insert(index);
        }
        if self.hidden_columns.contains(&self.col) {
            let next = (0..columns)
                .find(|column| !self.hidden_columns.contains(column))
                .unwrap_or(0);
            self.col = next;
        }
    }

    pub fn clamp(&mut self, rows: usize, columns: usize, height: usize) {
        self.ensure_widths(columns);
        self.row_digits = row_digits(rows);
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
        let gutter = if self.show_rownums {
            self.row_digits + 3
        } else {
            0
        };
        if usize::from(x - inner.x) < gutter {
            return None;
        }
        let row = self.top + (y - inner.y - 1) as usize;
        let columns = visible_columns_filtered(
            &self.widths,
            self.col,
            self.frozen,
            usize::from(inner.width.saturating_sub(gutter as u16)),
            &self.hidden_columns,
        );
        let mut offset = 0usize;
        let relative = usize::from(x - inner.x) - gutter;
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
        let gutter = if self.show_rownums {
            self.row_digits + 3
        } else {
            0
        };
        if usize::from(x - inner.x) < gutter {
            return None;
        }
        let relative = usize::from(x - inner.x) - gutter;
        let columns = visible_columns_filtered(
            &self.widths,
            self.col,
            self.frozen,
            usize::from(inner.width.saturating_sub(gutter as u16)),
            &self.hidden_columns,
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

/// Number of decimal digits needed for a 1-based row number.
pub fn row_digits(rows: usize) -> usize {
    rows.max(1).to_string().len()
}

const AUTO_WIDTH_MIN: usize = 4;
const AUTO_WIDTH_MAX: usize = 48;
const AUTO_WIDTH_SCAN_ROWS: usize = 200;

fn capped_display_width(text: &str, cap: usize) -> usize {
    let mut width = 0usize;
    for ch in text.chars() {
        width += ch.width().unwrap_or(0);
        if width >= cap {
            return cap;
        }
    }
    width
}

/// Natural width for one column: header plus room for a sort arrow, or the
/// widest sampled value, clamped so huge cells stay browsable.
pub fn fitted_column_width(set: &ResultSet, col: usize) -> usize {
    let header = set.columns.get(col).map_or(0, |name| {
        UnicodeWidthStr::width(name.as_str()).saturating_add(2)
    });
    let mut width = header;
    for row in set.rows.iter().take(AUTO_WIDTH_SCAN_ROWS) {
        if let Some(Some(value)) = row.get(col) {
            width = width.max(capped_display_width(value, AUTO_WIDTH_MAX));
        }
    }
    width.clamp(AUTO_WIDTH_MIN, AUTO_WIDTH_MAX)
}

/// Auto-fit all columns of a result set.
fn auto_fit_widths(set: &ResultSet) -> Vec<usize> {
    (0..set.columns.len())
        .map(|col| fitted_column_width(set, col))
        .collect()
}

fn resolved_widths(state: &GridState, set: &ResultSet) -> Vec<usize> {
    if state.widths.is_empty() {
        auto_fit_widths(set)
    } else {
        let mut widths = state.widths.clone();
        widths.resize(set.columns.len(), 14);
        widths
    }
}

/// Sticky row-number gutter width (includes a separator).
fn row_gutter(show: bool, rows: usize) -> usize {
    if show { row_digits(rows) + 3 } else { 0 }
}

/// Original row indices that should be rendered (all rows, or only matches
/// when the persistent row filter is on).
pub fn visible_row_indices(set: &ResultSet, state: &GridState) -> Vec<usize> {
    let needle = state.query.trim().to_lowercase();
    if !state.filter_only || needle.is_empty() {
        return (0..set.rows.len()).collect();
    }
    set.rows
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            row.iter().any(|cell| {
                cell.as_deref()
                    .map(|value| value.to_lowercase().contains(&needle))
                    .unwrap_or(false)
            })
        })
        .map(|(index, _)| index)
        .collect()
}

/// Cells occupied by one column, including its separator and the frozen divider.
fn column_span(widths: &[usize], index: usize, frozen: bool) -> usize {
    widths.get(index).copied().unwrap_or(14) + 1 + usize::from(frozen && index == 0)
}

/// Column indices visible in a window of `available` cells, skipping hidden columns.
/// Keeps the active column in view and always pins column 0 while frozen.
fn visible_columns_filtered(
    widths: &[usize],
    active_col: usize,
    frozen: bool,
    available: usize,
    hidden: &HashSet<usize>,
) -> Vec<usize> {
    let total = widths.len();
    if total == 0 {
        return Vec::new();
    }
    let cell_width = |index: usize| column_span(widths, index, frozen);
    let all: Vec<usize> = (0..total).filter(|index| !hidden.contains(index)).collect();
    if all.is_empty() {
        return Vec::new();
    }
    let all_width: usize = all.iter().map(|&index| cell_width(index)).sum();
    if all_width <= available {
        return all;
    }
    let frozen_pin = frozen && all.contains(&0);
    let floor_pos = usize::from(frozen_pin);
    if floor_pos >= all.len() {
        return vec![all[0]];
    }
    let mut columns = Vec::new();
    let mut used = 0;
    if frozen_pin {
        columns.push(0);
        used += cell_width(0);
    }
    let active_pos = all
        .iter()
        .position(|&column| column == active_col)
        .unwrap_or(floor_pos)
        .max(floor_pos)
        .min(all.len() - 1);
    let active = all[active_pos];
    if frozen_pin && active == 0 {
        let mut pos = floor_pos;
        while pos < all.len() && used + cell_width(all[pos]) <= available {
            columns.push(all[pos]);
            used += cell_width(all[pos]);
            pos += 1;
        }
        return columns;
    }
    let mut start_pos = active_pos;
    let mut span = cell_width(active);
    while start_pos > floor_pos && used + span + cell_width(all[start_pos - 1]) <= available {
        start_pos -= 1;
        span += cell_width(all[start_pos]);
    }
    for &column in &all[start_pos..=active_pos] {
        columns.push(column);
    }
    used += span;
    let mut next_pos = active_pos + 1;
    while next_pos < all.len() && used + cell_width(all[next_pos]) <= available {
        columns.push(all[next_pos]);
        used += cell_width(all[next_pos]);
        next_pos += 1;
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
    let base_title = if state.detail_mode {
        "detail".to_owned()
    } else if sets.len() > 1 {
        format!("results {}/{}", active + 1, sets.len())
    } else {
        "results".to_owned()
    };
    let (borders, border_type) = match state.border {
        0 => (Borders::NONE, ratatui::widgets::BorderType::Plain),
        2 => (Borders::ALL, ratatui::widgets::BorderType::Double),
        _ => (Borders::ALL, ratatui::widgets::BorderType::Plain),
    };
    let inner = grid_inner(area, state.border);
    let selected_set = sets.get(active).or_else(|| sets.first());
    let title = if let Some(set) = selected_set
        && !state.detail_mode
        && !state.expanded
        && !set.columns.is_empty()
    {
        let widths = resolved_widths(state, set);
        let gutter = row_gutter(state.show_rownums, set.rows.len());
        let available = usize::from(inner.width).saturating_sub(gutter);
        let columns = visible_columns_filtered(
            &widths,
            state.col,
            state.frozen,
            available,
            &state.hidden_columns,
        );
        let scroll_columns: usize = (0..set.columns.len())
            .filter(|index| !state.hidden_columns.contains(index))
            .count();
        if columns.len() < scroll_columns && !columns.is_empty() {
            format!(
                "{base_title} · cols {}-{}/{}",
                columns[0] + 1,
                columns[columns.len() - 1] + 1,
                set.columns.len()
            )
        } else {
            base_title
        }
    } else {
        base_title
    };
    let block = Block::default()
        .borders(borders)
        .border_type(border_type)
        .title(title)
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    frame.render_widget(block, area);

    let Some(set) = selected_set else {
        let lines = if inner.width >= 24 {
            vec![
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
            ]
        } else {
            vec![
                Line::from(Span::styled("No results", Style::new().fg(theme.muted()))),
                Line::from(""),
                Line::from(Span::styled(
                    ":connect <url>",
                    Style::new().fg(theme.foreground()),
                )),
                Line::from(Span::styled(
                    "Alt-Enter run",
                    Style::new().fg(theme.foreground()),
                )),
                Line::from(Span::styled(
                    "? help · Space menu",
                    Style::new().fg(theme.muted()),
                )),
            ]
        };
        frame.render_widget(
            Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }),
            inner,
        );
        return;
    };

    let widths = resolved_widths(state, set);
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
    let gutter = row_gutter(state.show_rownums, set.rows.len());
    let digits = row_digits(set.rows.len());
    let available = usize::from(inner.width).saturating_sub(gutter);
    let columns = visible_columns_filtered(
        &widths,
        state.col,
        state.frozen,
        available,
        &state.hidden_columns,
    );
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
    let header = if gutter > 0 {
        with_row_gutter(header, format!(" {:>digits$} │", "#"), theme)
    } else {
        header
    };
    lines.push(header);
    let row_indices = visible_row_indices(set, state);
    let start_pos = if row_indices.is_empty() {
        0
    } else {
        row_indices
            .iter()
            .position(|row| *row >= state.top)
            .unwrap_or(row_indices.len().saturating_sub(1))
            .min(row_indices.len().saturating_sub(visible))
    };
    for offset in 0..visible {
        let Some(&index) = row_indices.get(start_pos + offset) else {
            break;
        };
        let Some(row) = set.rows.get(index) else {
            continue;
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
        let line = build_visible_line(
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
        );
        let line = if gutter > 0 {
            with_row_gutter(line, format!(" {:>digits$} │", index + 1), theme)
        } else {
            line
        };
        lines.push(line);
    }
    if set.truncated {
        lines.push(Line::from(Span::styled(
            " truncated — press space e to export all",
            Style::new().fg(theme.accent_text()),
        )));
    }
    frame.render_widget(Paragraph::new(lines), inner);
    if state.border != 0 && !columns.is_empty() {
        let (pin_w, start_col) = if state.frozen && columns.first() == Some(&0) && columns.len() > 1
        {
            (column_span(&widths, 0, state.frozen), 1)
        } else {
            (0, 0)
        };
        let shown: Vec<usize> = (0..set.columns.len())
            .filter(|index| !state.hidden_columns.contains(index))
            .collect();
        let content_w: usize = shown
            .iter()
            .map(|&index| column_span(&widths, index, state.frozen))
            .sum();
        let view_w = available.saturating_sub(pin_w);
        let first = columns.get(start_col).copied().unwrap_or(start_col);
        let offset: usize = shown
            .iter()
            .copied()
            .take_while(|&index| index < first)
            .skip(usize::from(pin_w > 0))
            .map(|index| column_span(&widths, index, state.frozen))
            .sum();
        if view_w > 0 {
            crate::scroll::render_horizontal(frame, area, offset, view_w, content_w, theme);
        }
    }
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
    let column = set
        .columns
        .get(state.col)
        .cloned()
        .unwrap_or_else(|| "cell".into());
    let title = format!("inspect · {column} · Esc close");
    // Clear the covered grid cells so the inspector never leaks rows behind it.
    frame.render_widget(ratatui::widgets::Clear, area);
    let widget = Paragraph::new(value)
        .wrap(ratatui::widgets::Wrap { trim: false })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(title)
                .border_style(Style::new().fg(theme.accent()))
                .style(Style::new().fg(theme.foreground()).bg(theme.background())),
        );
    frame.render_widget(widget, area);
}

#[allow(clippy::too_many_arguments)]
fn with_row_gutter(line: Line<'static>, label: String, theme: &Theme) -> Line<'static> {
    let mut spans = Vec::with_capacity(line.spans.len() + 1);
    spans.push(Span::styled(label, Style::new().fg(theme.muted())));
    spans.extend(line.spans);
    Line::from(spans)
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
        let is_numeric = numeric.get(index).copied().unwrap_or(false);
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
        let padded = pad_cell(&text, width, is_numeric);
        let mut style = if header {
            Style::new()
                .fg(if index == state.col {
                    theme.accent_text()
                } else {
                    theme.foreground()
                })
                .bg(theme.sidebar())
                .add_modifier(Modifier::BOLD)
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
    fn inspector_clears_grid_underneath_and_wraps() {
        let set = sample();
        let mut state = GridState::default();
        state.ensure_widths(3);
        state.row = 0;
        state.col = 2;
        let rendered = render_to_string(40, 8, |frame| {
            render(
                frame,
                frame.area(),
                std::slice::from_ref(&set),
                0,
                &state,
                &Theme::default(),
                false,
            );
            render_inspector(frame, frame.area(), &set, &state, &Theme::default());
        });
        assert!(rendered.contains("inspect · spend"), "{rendered}");
        assert!(!rendered.contains("ada@example.dev"), "{rendered}");
        assert!(!rendered.contains("name"), "{rendered}");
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
    fn hidden_columns_are_skipped_in_layout_and_render() {
        let set = sample();
        let mut state = GridState::default();
        state.ensure_widths(3);
        state.hidden_columns.insert(1);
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
        assert!(!rendered.contains("email"), "{rendered}");
        assert!(rendered.contains("id"), "{rendered}");
        assert!(rendered.contains("spend"), "{rendered}");
        let cols =
            super::visible_columns_filtered(&[10, 10, 10], 0, false, 80, &state.hidden_columns);
        assert!(!cols.contains(&1));
        state.toggle_column_hidden(1, 3);
        assert!(!state.hidden_columns.contains(&1));
    }

    #[test]
    fn visible_columns_scrolls_to_active_column() {
        use std::collections::HashSet;
        let none = HashSet::new();
        let widths = vec![10; 8];
        let cols = super::visible_columns_filtered(&widths, 7, false, 40, &none);
        assert!(cols.contains(&7));
        assert!(!cols.contains(&0));
        assert!(!cols.is_empty());
        // Frozen keeps column 0 pinned while scrolling to the active one.
        let frozen = super::visible_columns_filtered(&widths, 7, true, 40, &none);
        assert_eq!(frozen.first(), Some(&0));
        assert!(frozen.contains(&7));
        // Everything fits: all columns returned.
        let tight = super::visible_columns_filtered(&[4, 4], 1, false, 80, &none);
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
    fn auto_fit_uses_natural_widths_and_caps_huge_cells() {
        let set = sample();
        assert_eq!(super::auto_fit_widths(&set), vec![4, 17, 7]);
        let mut wide = sample();
        wide.columns.push("blob".into());
        wide.rows[0].push(Some("x".repeat(500)));
        let widths = super::auto_fit_widths(&wide);
        assert_eq!(widths[3], super::AUTO_WIDTH_MAX);
        assert_eq!(super::fitted_column_width(&set, 1), 17);
        // Empty state widths do not require callers to pre-resize.
        let mut state = GridState::default();
        state.fit_widths(&set);
        assert_eq!(state.widths, vec![4, 17, 7]);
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
        // so column 1 starts at x=6. Numeric headers align right with values.
        assert_eq!(buffer[(6, 1)].symbol(), " ");
        assert_eq!(buffer[(8, 1)].symbol(), "i");
        assert_eq!(buffer[(9, 1)].symbol(), "d");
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
