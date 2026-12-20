//! Terminal schema map modal: table cards arranged on a pannable canvas with
//! foreign-key connectors and a side panel for the selected table.

use crate::theme::Theme;
use pgx_db::schema_graph::{GraphTable, SchemaGraph};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Debug, Clone, Default)]
pub struct SchemaMapState {
    pub selected: usize,
    pub offset_x: i16,
    pub offset_y: i16,
    pub compact: bool,
}

impl SchemaMapState {
    pub fn clamp(&mut self, tables: usize) {
        if tables == 0 {
            self.selected = 0;
        } else {
            self.selected = self.selected.min(tables - 1);
        }
    }

    pub fn select_next(&mut self, forward: bool, tables: usize) {
        if tables == 0 {
            self.selected = 0;
            return;
        }
        self.selected = if forward {
            (self.selected + 1) % tables
        } else {
            (self.selected + tables - 1) % tables
        };
    }

    pub fn select_edge(&mut self, end: bool, tables: usize) {
        if tables > 0 {
            self.selected = if end { tables - 1 } else { 0 };
        }
    }

    pub fn pan(&mut self, dx: i16, dy: i16) {
        self.offset_x = self.offset_x.saturating_add(dx).clamp(-500, 500);
        self.offset_y = self.offset_y.saturating_add(dy).clamp(-500, 500);
    }

    pub fn toggle_compact(&mut self) {
        self.compact = !self.compact;
    }

    pub fn reset(&mut self) {
        self.offset_x = 0;
        self.offset_y = 0;
        self.compact = false;
    }
}

fn truncated(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(text) <= width {
        return text.to_owned();
    }
    let budget = width.saturating_sub(1);
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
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

fn padded(text: &str, width: usize) -> String {
    let text = truncated(text, width);
    let used = UnicodeWidthStr::width(text.as_str());
    let mut out = text;
    out.push_str(&" ".repeat(width.saturating_sub(used)));
    out
}

fn card_lines(
    table: &GraphTable,
    width: usize,
    max_cols: usize,
    graph: &SchemaGraph,
) -> Vec<String> {
    let title = format!(" {}.{} ", table.schema, table.name);
    let title = truncated(&title, width.saturating_sub(3).max(1));
    let title_w = UnicodeWidthStr::width(title.as_str());
    let fill = width.saturating_sub(3 + title_w);
    let mut lines = vec![format!("┌─{}{}┐", title, "─".repeat(fill))];
    let fk_columns: Vec<&str> = graph
        .edges
        .iter()
        .filter(|edge| edge.from_schema == table.schema && edge.from_table == table.name)
        .map(|edge| edge.from_column.as_str())
        .collect();
    let inner = width.saturating_sub(2);
    for index in 0..max_cols {
        let content = match table.columns.get(index) {
            Some(column) => {
                let marker = if column.pk {
                    "pk"
                } else if fk_columns.contains(&column.name.as_str()) {
                    "fk"
                } else {
                    "  "
                };
                format!(" {} {} {}", marker, column.name, column.data_type)
            }
            None => String::new(),
        };
        lines.push(format!("│{}│", padded(&content, inner)));
    }
    lines.push(format!("└{}┘", "─".repeat(inner)));
    lines
}

fn draw_text(buffer: &mut Buffer, clip: Rect, x: i32, y: i32, text: &str, style: Style) {
    if y < i32::from(clip.y) || y >= i32::from(clip.bottom()) {
        return;
    }
    let mut col = x;
    for ch in text.chars() {
        let w = i32::from(ch.width().unwrap_or(1).max(1) as u16);
        if col >= i32::from(clip.x) && col + w <= i32::from(clip.right()) {
            let cell = &mut buffer[(col as u16, y as u16)];
            cell.set_symbol(&ch.to_string());
            cell.set_style(style);
        }
        col += w;
    }
}

fn put_edge(buffer: &mut Buffer, clip: Rect, x: i32, y: i32, symbol: &str, style: Style) {
    if x < i32::from(clip.x)
        || x >= i32::from(clip.right())
        || y < i32::from(clip.y)
        || y >= i32::from(clip.bottom())
    {
        return;
    }
    let cell = &mut buffer[(x as u16, y as u16)];
    if cell.symbol() == " " {
        cell.set_symbol(symbol);
        cell.set_style(style);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_edge(buffer: &mut Buffer, clip: Rect, from: (i32, i32), to: (i32, i32), style: Style) {
    let (x1, y1) = from;
    let (x2, y2) = to;
    if (x1 - x2).abs() >= (y1 - y2).abs() {
        let step = if x2 >= x1 { 1 } else { -1 };
        let mut x = x1;
        while x != x2 {
            put_edge(buffer, clip, x, y1, "─", style);
            x += step;
        }
        let step = if y2 >= y1 { 1 } else { -1 };
        let mut y = y1;
        while y != y2 {
            put_edge(buffer, clip, x2, y, "│", style);
            y += step;
        }
        put_edge(
            buffer,
            clip,
            x2 - step.signum(),
            y2,
            if step > 0 { "▼" } else { "▲" },
            style,
        );
        if step > 0 {
            put_edge(buffer, clip, x2, y2, "▶", style);
        }
    } else {
        let step = if y2 >= y1 { 1 } else { -1 };
        let mut y = y1;
        while y != y2 {
            put_edge(buffer, clip, x1, y, "│", style);
            y += step;
        }
        let step_x = if x2 >= x1 { 1 } else { -1 };
        let mut x = x1;
        while x != x2 {
            put_edge(buffer, clip, x, y2, "─", style);
            x += step_x;
        }
        put_edge(
            buffer,
            clip,
            x2,
            y2,
            if step_x > 0 { "▶" } else { "◀" },
            style,
        );
    }
}

pub fn render(
    frame: &mut Frame<'_>,
    area: Rect,
    state: &SchemaMapState,
    graph: &SchemaGraph,
    theme: &Theme,
) {
    let modal = area;
    let title = format!(
        "schema map · {} tables · {} relations · h/j/k/l pan · Tab select · Enter query · Esc",
        graph.tables.len(),
        graph.edges.len()
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .title(truncated(&title, modal.width.saturating_sub(4) as usize))
        .border_style(Style::new().fg(theme.accent()))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let info_width = if inner.width >= 72 { 32 } else { 0 };
    let canvas = Rect {
        x: inner.x,
        y: inner.y,
        width: inner.width.saturating_sub(info_width),
        height: inner.height,
    };

    if graph.tables.is_empty() {
        frame.render_widget(
            Paragraph::new("No tables loaded — connect to a database and press r")
                .style(Style::new().fg(theme.muted()).bg(theme.background())),
            canvas,
        );
    } else {
        let max_cols = if state.compact { 2 } else { 6 };
        let max_cols_used = graph
            .tables
            .iter()
            .map(|table| table.columns.len())
            .max()
            .unwrap_or(0)
            .min(max_cols)
            .max(1);
        let mut widest = 22usize;
        for table in &graph.tables {
            widest = widest.max(
                UnicodeWidthStr::width(format!("{}.{}", table.schema, table.name).as_str()) + 6,
            );
            for column in table.columns.iter().take(max_cols) {
                let line = format!(
                    "  {} {} {}",
                    if column.pk { "pk" } else { "  " },
                    column.name,
                    column.data_type
                );
                widest = widest.max(UnicodeWidthStr::width(line.as_str()) + 3);
            }
        }
        let card_w = widest
            .min(38)
            .min(canvas.width.saturating_sub(2) as usize)
            .max(12);
        let card_h = 2 + max_cols_used + 1;
        let gap_x = 4usize;
        let gap_y = 2usize;
        let grid_cols = ((canvas.width as usize + gap_x) / (card_w + gap_x)).max(1);
        let step_x = (card_w + gap_x) as i32;
        let step_y = (card_h + gap_y) as i32;
        let screen_pos = |index: usize| -> (i32, i32) {
            let col = index % grid_cols;
            let row = index / grid_cols;
            (
                i32::from(canvas.x) + 1 + col as i32 * step_x - i32::from(state.offset_x),
                i32::from(canvas.y) + row as i32 * step_y - i32::from(state.offset_y),
            )
        };
        let positions: Vec<(i32, i32)> = (0..graph.tables.len()).map(screen_pos).collect();

        // Connectors first, boxes second, so cards stay readable.
        let edge_style = Style::new().fg(theme.muted());
        for edge in &graph.edges {
            let from_index = graph.tables.iter().position(|table| {
                table.schema == edge.from_schema && table.name == edge.from_table
            });
            let to_index = graph
                .tables
                .iter()
                .position(|table| table.schema == edge.to_schema && table.name == edge.to_table);
            if let (Some(from_index), Some(to_index)) = (from_index, to_index) {
                if from_index == to_index {
                    continue;
                }
                let (fx, fy) = positions[from_index];
                let (tx, ty) = positions[to_index];
                let from_center = (fx + card_w as i32 / 2, fy + card_h as i32 / 2);
                let to_center = (tx + card_w as i32 / 2, ty + card_h as i32 / 2);
                draw_edge(
                    frame.buffer_mut(),
                    canvas,
                    from_center,
                    to_center,
                    edge_style,
                );
            }
        }

        let border_style = Style::new().fg(theme.border()).bg(theme.background());
        let selected_border = Style::new()
            .fg(theme.accent())
            .bg(theme.background())
            .add_modifier(Modifier::BOLD);
        let body_style = Style::new().fg(theme.foreground()).bg(theme.background());
        for (index, table) in graph.tables.iter().enumerate() {
            let (x, y) = positions[index];
            let selected = index == state.selected;
            let bstyle = if selected {
                selected_border
            } else {
                border_style
            };
            let lines = card_lines(table, card_w, max_cols_used, graph);
            for (row, line) in lines.iter().enumerate() {
                let style = if line.starts_with('│') {
                    if selected && row == 1 {
                        Style::new().fg(theme.accent()).bg(theme.background())
                    } else {
                        body_style
                    }
                } else {
                    bstyle
                };
                draw_text(frame.buffer_mut(), canvas, x, y + row as i32, line, style);
            }
        }
    }

    if info_width > 0 {
        let info = Rect {
            x: inner.x + inner.width - info_width,
            y: inner.y,
            width: info_width,
            height: inner.height,
        };
        let block = Block::default()
            .borders(Borders::LEFT)
            .title(" table ")
            .border_style(Style::new().fg(theme.border()))
            .style(Style::new().fg(theme.foreground()).bg(theme.background()));
        let body = block.inner(info);
        frame.render_widget(block, info);
        let lines = info_lines(
            state,
            graph,
            theme,
            body.width as usize,
            body.height as usize,
        );
        frame.render_widget(
            Paragraph::new(lines).style(Style::new().fg(theme.foreground()).bg(theme.background())),
            body,
        );
    }
}

fn info_lines(
    state: &SchemaMapState,
    graph: &SchemaGraph,
    theme: &Theme,
    width: usize,
    height: usize,
) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let Some(table) = graph.tables.get(state.selected) else {
        lines.push(Line::from(Span::styled(
            "No table selected".to_owned(),
            Style::new().fg(theme.muted()),
        )));
        return lines;
    };
    lines.push(Line::from(Span::styled(
        truncated(&format!("{}.{}", table.schema, table.name), width),
        Style::new().fg(theme.accent()).add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "Columns".to_owned(),
        Style::new().fg(theme.muted()),
    )));
    for column in &table.columns {
        let marker = if column.pk { "pk" } else { "  " };
        let text = format!(" {} {} {}", marker, column.name, column.data_type);
        lines.push(Line::from(Span::styled(
            truncated(&text, width),
            if column.pk {
                Style::new().fg(theme.accent())
            } else {
                Style::new().fg(theme.foreground())
            },
        )));
    }
    let edges = graph.edges_for(&table.schema, &table.name);
    if !edges.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Relations".to_owned(),
            Style::new().fg(theme.muted()),
        )));
        for edge in edges {
            let text = if edge.from_schema == table.schema && edge.from_table == table.name {
                format!(" → {}.{}.{}", edge.to_schema, edge.to_table, edge.to_column)
            } else {
                format!(
                    " ← {}.{}.{}",
                    edge.from_schema, edge.from_table, edge.from_column
                )
            };
            lines.push(Line::from(Span::styled(
                truncated(&text, width),
                Style::new().fg(theme.accent()),
            )));
        }
    }
    if height > 2 {
        while lines.len() < height.saturating_sub(2) {
            lines.push(Line::from(""));
        }
        lines.push(Line::from(Span::styled(
            "Enter  query selected table".to_owned(),
            Style::new().fg(theme.muted()),
        )));
    }
    lines.truncate(height);
    lines
}

#[cfg(test)]
mod tests {
    use super::{SchemaMapState, render};
    use crate::{testing::render_to_string, theme::Theme};
    use pgx_db::schema_graph::{GraphColumn, GraphEdge, GraphTable, SchemaGraph};

    fn graph() -> SchemaGraph {
        SchemaGraph {
            tables: vec![
                GraphTable {
                    schema: "public".into(),
                    name: "users".into(),
                    columns: vec![
                        GraphColumn {
                            name: "id".into(),
                            data_type: "integer".into(),
                            pk: true,
                        },
                        GraphColumn {
                            name: "name".into(),
                            data_type: "text".into(),
                            pk: false,
                        },
                    ],
                },
                GraphTable {
                    schema: "public".into(),
                    name: "orders".into(),
                    columns: vec![
                        GraphColumn {
                            name: "id".into(),
                            data_type: "integer".into(),
                            pk: true,
                        },
                        GraphColumn {
                            name: "user_id".into(),
                            data_type: "integer".into(),
                            pk: false,
                        },
                    ],
                },
            ],
            edges: vec![GraphEdge {
                from_schema: "public".into(),
                from_table: "orders".into(),
                from_column: "user_id".into(),
                to_schema: "public".into(),
                to_table: "users".into(),
                to_column: "id".into(),
            }],
        }
    }

    #[test]
    fn state_navigation_and_pan_clamp() {
        let mut state = SchemaMapState::default();
        state.select_next(true, 2);
        assert_eq!(state.selected, 1);
        state.select_next(true, 2);
        assert_eq!(state.selected, 0);
        state.select_next(false, 2);
        assert_eq!(state.selected, 1);
        state.select_edge(false, 2);
        assert_eq!(state.selected, 0);
        state.select_edge(true, 2);
        assert_eq!(state.selected, 1);
        state.pan(10, -10);
        assert_eq!((state.offset_x, state.offset_y), (10, -10));
        state.toggle_compact();
        assert!(state.compact);
        state.reset();
        assert_eq!((state.offset_x, state.offset_y), (0, 0));
        assert!(!state.compact);
    }

    #[test]
    fn renders_tables_edges_and_info() {
        let state = SchemaMapState::default();
        let rendered = render_to_string(100, 30, |frame| {
            render(frame, frame.area(), &state, &graph(), &Theme::default());
        });
        assert!(rendered.contains("schema map"), "{rendered}");
        assert!(rendered.contains("public.users"), "{rendered}");
        assert!(rendered.contains("public.orders"), "{rendered}");
        assert!(rendered.contains("user_id"), "{rendered}");
        assert!(rendered.contains("Columns"), "{rendered}");
        assert!(rendered.contains("query selected table"), "{rendered}");
    }

    #[test]
    fn renders_empty_graph_message() {
        let state = SchemaMapState::default();
        let rendered = render_to_string(80, 24, |frame| {
            render(
                frame,
                frame.area(),
                &state,
                &SchemaGraph::default(),
                &Theme::default(),
            );
        });
        assert!(rendered.contains("No tables loaded"), "{rendered}");
    }
}
