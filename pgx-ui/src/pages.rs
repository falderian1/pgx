//! Top page tabs (SQL / History / Connections / Settings) and the
//! per-page sidebar/main widgets. VS Code-style: page tabs sit above
//! everything; the SQL page keeps sidebar + editor + bottom panel,
//! the other pages swap sidebar and main content.

use crate::theme::Theme;
use pgx_db::history::HistoryEntry;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

/// One top-level page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Sql,
    History,
    Connections,
    Settings,
}

impl Page {
    pub const ALL: [Page; 4] = [Page::Sql, Page::History, Page::Connections, Page::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Page::Sql => "SQL Editor",
            Page::History => "History",
            Page::Connections => "Connections",
            Page::Settings => "Settings",
        }
    }

    fn tab_label(self) -> &'static str {
        match self {
            Page::Sql => "▣ SQL Editor",
            Page::History => "↺ History",
            Page::Connections => "⌘ Connections",
            Page::Settings => "⚙ Settings",
        }
    }

    pub fn next(self) -> Page {
        let index = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

const BRAND: &str = " pgx ";

fn tab_width(page: Page) -> u16 {
    page.tab_label().chars().count() as u16 + 2
}

/// Which page tab contains `x` on the tab-bar row, if any.
pub fn page_at(area: Rect, x: u16, y: u16) -> Option<Page> {
    if y != area.y || x < area.x {
        return None;
    }
    let mut start = area.x + BRAND.chars().count() as u16;
    for page in Page::ALL {
        let width = tab_width(page);
        if x >= start && x < start + width {
            return Some(page);
        }
        start += width;
    }
    None
}

/// Render the top page-tab bar.
pub fn render_tabs(frame: &mut Frame<'_>, area: Rect, active: Page, theme: &Theme) {
    let mut spans = vec![Span::styled(
        BRAND.to_owned(),
        Style::new()
            .fg(theme.accent())
            .bg(theme.sidebar())
            .add_modifier(Modifier::BOLD),
    )];
    let mut left = BRAND.chars().count() as u16;
    for page in Page::ALL {
        let text = format!(" {} ", page.tab_label());
        left += text.chars().count() as u16;
        let style = if page == active {
            Style::new().fg(theme.background()).bg(theme.accent())
        } else {
            Style::new().fg(theme.muted()).bg(theme.sidebar())
        };
        spans.push(Span::styled(text, style));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(theme.sidebar())),
        area,
    );
    render_right(
        frame,
        area,
        left,
        "space menu · : commands",
        Style::new().fg(theme.muted()).bg(theme.sidebar()),
    );
}

fn render_right(frame: &mut Frame<'_>, area: Rect, left: u16, text: &str, style: Style) {
    let width = text.chars().count() as u16 + 2;
    if area.width <= left + width {
        return;
    }
    let rect = Rect {
        x: area.x + area.width - width,
        y: area.y,
        width,
        height: 1,
    };
    let alignment = ratatui::layout::Alignment::Right;
    frame.render_widget(
        Paragraph::new(text.to_owned())
            .style(style)
            .alignment(alignment),
        rect,
    );
}

fn block(title: &str, focused: bool, theme: &Theme) -> Block<'static> {
    let border = if focused {
        theme.accent()
    } else {
        theme.border()
    };
    Block::default()
        .borders(Borders::ALL)
        .title(title.to_owned())
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()))
}

/// Bottom-panel tab: results grid or plain output log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelTab {
    #[default]
    Results,
    Output,
}

impl PanelTab {
    pub fn label(self) -> &'static str {
        match self {
            PanelTab::Results => "RESULTS",
            PanelTab::Output => "OUTPUT",
        }
    }

    pub fn next(self) -> PanelTab {
        match self {
            PanelTab::Results => PanelTab::Output,
            PanelTab::Output => PanelTab::Results,
        }
    }
}

/// Render the bottom-panel tab row above the results/output body.
pub fn render_panel_tabs(
    frame: &mut Frame<'_>,
    area: Rect,
    active: PanelTab,
    meta: &str,
    theme: &Theme,
) {
    let mut spans = Vec::new();
    let mut left = 0u16;
    for tab in [PanelTab::Results, PanelTab::Output] {
        let text = format!(" {} ", tab.label());
        left += text.chars().count() as u16;
        let style = if tab == active {
            Style::new()
                .fg(theme.accent())
                .add_modifier(Modifier::UNDERLINED)
        } else {
            Style::new().fg(theme.muted())
        };
        spans.push(Span::styled(text, style));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(theme.sidebar())),
        area,
    );
    if !meta.is_empty() {
        render_right(
            frame,
            area,
            left,
            meta,
            Style::new().fg(theme.muted()).bg(theme.sidebar()),
        );
    }
}

/// Which page tab (if any) a click on the panel-tab row hit.
pub fn panel_tab_at(area: Rect, x: u16, y: u16) -> Option<PanelTab> {
    if y != area.y || x < area.x {
        return None;
    }
    let mut start = area.x;
    for tab in [PanelTab::Results, PanelTab::Output] {
        let width = tab.label().chars().count() as u16 + 2;
        if x >= start && x < start + width {
            return Some(tab);
        }
        start += width;
    }
    None
}

// ---------------------------------------------------------------- settings

pub const SETTING_COUNT: usize = 5;

fn settings_rows(
    theme_name: &str,
    tree_width: f32,
    editor_height: f32,
    read_only: bool,
    confirm_dangerous: bool,
) -> Vec<(&'static str, String, &'static str)> {
    vec![
        (
            "Theme",
            theme_name.to_owned(),
            "built-in themes: petrol, default (:theme <name>)",
        ),
        (
            "Sidebar width",
            format!("{}%", (tree_width * 100.0) as u16),
            "schema panel share of width (h/l adjust, drag border)",
        ),
        (
            "Editor / panel split",
            format!("editor {}%", (editor_height * 100.0) as u16),
            "editor share of the main column (h/l adjust, drag border)",
        ),
        (
            "Read-only",
            if read_only { "[x] on" } else { "[ ] off" }.into(),
            "reject writes; SET default_transaction_read_only on connect",
        ),
        (
            "Confirm dangerous",
            if confirm_dangerous {
                "[x] on"
            } else {
                "[ ] off"
            }
            .into(),
            "prompt before DROP / TRUNCATE / UPDATE·DELETE without WHERE",
        ),
    ]
}

/// Settings sidebar: the row names, selection mirrors the main list.
pub fn render_settings_sidebar(
    frame: &mut Frame<'_>,
    area: Rect,
    selected: usize,
    focused: bool,
    theme: &Theme,
) {
    let names = [
        "Theme",
        "Sidebar width",
        "Editor / panel split",
        "Read-only",
        "Confirm dangerous",
    ];
    let inner = block("settings", focused, theme).inner(area);
    frame.render_widget(block("settings", focused, theme), area);
    let lines: Vec<Line<'static>> = names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let style = if index == selected {
                Style::new().bg(theme.accent()).fg(theme.background())
            } else {
                Style::new().fg(theme.foreground())
            };
            Line::from(Span::styled(format!(" {name}"), style))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Values shown on the Settings page.
#[derive(Debug, Clone, Copy)]
pub struct SettingsView<'a> {
    pub theme_name: &'a str,
    pub tree_width: f32,
    pub editor_height: f32,
    pub read_only: bool,
    pub confirm_dangerous: bool,
    pub selected: usize,
}

/// Settings main: value rows mirroring `~/.config/pgx/config.toml` keys.
pub fn render_settings(
    frame: &mut Frame<'_>,
    area: Rect,
    view: SettingsView<'_>,
    focused: bool,
    theme: &Theme,
) {
    let rows = settings_rows(
        view.theme_name,
        view.tree_width,
        view.editor_height,
        view.read_only,
        view.confirm_dangerous,
    );
    let selected = view.selected;
    let title = "settings — j/k move · Enter toggle · h/l adjust";
    let inner = block(title, focused, theme).inner(area);
    frame.render_widget(block(title, focused, theme), area);
    let mut lines = Vec::new();
    for (index, (name, value, desc)) in rows.iter().enumerate() {
        let marker = if index == selected { "▸ " } else { "  " };
        let mut spans = vec![
            Span::styled(marker.to_owned(), Style::new().fg(theme.accent())),
            Span::styled(format!("{name:<22}"), Style::new().fg(theme.foreground())),
            Span::styled(value.clone(), Style::new().fg(theme.accent())),
        ];
        if index == selected {
            for span in &mut spans {
                span.style = span.style.bg(theme.sidebar());
            }
        }
        lines.push(Line::from(spans));
        lines.push(Line::from(Span::styled(
            format!("    {desc}"),
            Style::new().fg(theme.muted()),
        )));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

// ------------------------------------------------------------- connections

/// Connections sidebar: the (single) current connection.
pub fn render_connections_sidebar(
    frame: &mut Frame<'_>,
    area: Rect,
    connected: bool,
    label: &str,
    focused: bool,
    theme: &Theme,
) {
    let inner = block("connections", focused, theme).inner(area);
    frame.render_widget(block("connections", focused, theme), area);
    let dot = if connected { "●" } else { "○" };
    let lines = vec![
        Line::from(Span::styled(
            format!("{dot} {label}"),
            Style::new().bg(theme.accent()).fg(theme.background()),
        )),
        Line::from(Span::styled(
            " :connect <url>  switch",
            Style::new().fg(theme.muted()),
        )),
        Line::from(Span::styled(
            " Enter           reconnect",
            Style::new().fg(theme.muted()),
        )),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Connections main: current connection detail.
pub fn render_connections(
    frame: &mut Frame<'_>,
    area: Rect,
    connected: bool,
    label: &str,
    txn: &str,
    read_only: bool,
    theme: &Theme,
) {
    let title = "connections — :connect <url>";
    let inner = block(title, false, theme).inner(area);
    frame.render_widget(block(title, false, theme), area);
    let dot = if connected { "●" } else { "○" };
    let dot_color = if connected {
        theme.color("#73C991")
    } else {
        theme.muted()
    };
    let lines = vec![
        Line::from(vec![
            Span::styled(format!("{dot} "), Style::new().fg(dot_color)),
            Span::styled(label.to_owned(), Style::new().fg(theme.foreground())),
        ]),
        Line::from(Span::styled(
            format!(
                "  transaction: {txn} · read-only: {}",
                if read_only { "yes" } else { "no" }
            ),
            Style::new().fg(theme.muted()),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Saved connections are not stored in v1 — pass a URL or PG* env:",
            Style::new().fg(theme.muted()),
        )),
        Line::from(Span::styled(
            "  pgx postgres://user@host/db   ·   :connect <url>",
            Style::new().fg(theme.foreground()),
        )),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

// ------------------------------------------------------------------ history

fn time_of_day(epoch_secs: u64) -> String {
    format!(
        "{:02}:{:02}",
        (epoch_secs / 3600) % 24,
        (epoch_secs / 60) % 60
    )
}

fn truncate(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    if flat.chars().count() <= max {
        flat
    } else if max == 0 {
        String::new()
    } else {
        let mut out: String = flat.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

/// History sidebar: newest statements first, `/` query in the title.
pub fn render_history_sidebar(
    frame: &mut Frame<'_>,
    area: Rect,
    entries: &[&HistoryEntry],
    selected: usize,
    query: &str,
    focused: bool,
    theme: &Theme,
) {
    let title = if query.is_empty() {
        "history".to_owned()
    } else {
        format!("history /{query}")
    };
    let inner = block(&title, focused, theme).inner(area);
    frame.render_widget(block(&title, focused, theme), area);
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new("no history yet — run a statement with Alt-Enter"),
            inner,
        );
        return;
    }
    let width = inner.width.saturating_sub(1) as usize;
    let visible = inner.height as usize;
    let start = selected.saturating_sub(visible.saturating_sub(1).min(selected));
    let lines: Vec<Line<'static>> = entries
        .iter()
        .skip(start)
        .take(visible)
        .enumerate()
        .map(|(offset, entry)| {
            let index = start + offset;
            let style = if index == selected {
                Style::new().bg(theme.accent()).fg(theme.background())
            } else {
                Style::new().fg(theme.foreground())
            };
            Line::from(Span::styled(
                format!(" {}", truncate(&entry.sql, width.saturating_sub(1))),
                style,
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// History main: full statement table for the selected entry.
pub fn render_history_page(
    frame: &mut Frame<'_>,
    area: Rect,
    entries: &[&HistoryEntry],
    selected: usize,
    top: usize,
    theme: &Theme,
) {
    let title = "history — Enter opens in SQL · / filter · Esc back";
    let inner = block(title, false, theme).inner(area);
    frame.render_widget(block(title, false, theme), area);
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new("no history yet — run a statement with Alt-Enter"),
            inner,
        );
        return;
    }
    let sql_width = (inner.width as usize).saturating_sub(36).max(8);
    let mut lines = vec![Line::from(Span::styled(
        format!("    {:<sql_width$}  status   duration  time", "statement"),
        Style::new().fg(theme.muted()),
    ))];
    let visible = (inner.height as usize).saturating_sub(1);
    for (offset, entry) in entries.iter().skip(top).take(visible).enumerate() {
        let index = top + offset;
        let mark = if entry.success { "✓" } else { "✗" };
        let text = format!(
            "{mark} {}  {:<7} {:>6}ms  {}",
            truncate(&entry.sql, sql_width),
            if entry.success { "ok" } else { "failed" },
            entry.duration_ms,
            time_of_day(entry.at),
        );
        let style = if index == selected {
            Style::new().bg(theme.accent()).fg(theme.background())
        } else if entry.success {
            Style::new().fg(theme.foreground())
        } else {
            Style::new().fg(theme.color("#D97062"))
        };
        lines.push(Line::from(Span::styled(text, style)));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

#[cfg(test)]
mod tests {
    use super::{
        Page, PanelTab, page_at, panel_tab_at, render_history_page, render_settings, render_tabs,
    };
    use crate::{testing::render_to_string, theme::Theme};
    use pgx_db::history::HistoryEntry;
    use ratatui::layout::Rect;

    #[test]
    fn page_at_maps_tab_spans() {
        let area = Rect::new(0, 0, 100, 1);
        assert_eq!(page_at(area, 2, 0), None);
        assert_eq!(page_at(area, 6, 0), Some(Page::Sql));
        assert_eq!(page_at(area, 20, 0), Some(Page::History));
        assert_eq!(page_at(area, 31, 0), Some(Page::Connections));
        assert_eq!(page_at(area, 47, 0), Some(Page::Settings));
        assert_eq!(page_at(area, 6, 1), None);
    }

    #[test]
    fn panel_tab_at_maps_spans() {
        let area = Rect::new(0, 5, 100, 1);
        assert_eq!(panel_tab_at(area, 1, 5), Some(PanelTab::Results));
        assert_eq!(panel_tab_at(area, 11, 5), Some(PanelTab::Output));
        assert_eq!(panel_tab_at(area, 30, 5), None);
    }

    #[test]
    fn tabs_snapshot() {
        let rendered = render_to_string(80, 1, |frame| {
            render_tabs(frame, frame.area(), Page::History, &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn settings_snapshot() {
        use super::SettingsView;
        let rendered = render_to_string(70, 14, |frame| {
            render_settings(
                frame,
                frame.area(),
                SettingsView {
                    theme_name: "petrol",
                    tree_width: 0.20,
                    editor_height: 0.45,
                    read_only: false,
                    confirm_dangerous: true,
                    selected: 3,
                },
                false,
                &Theme::default(),
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn history_page_snapshot() {
        let entries = [
            HistoryEntry {
                sql: "select c.id, count(o.id) from customers c".into(),
                connection: "dev".into(),
                at: 1_700_000_000,
                duration_ms: 18,
                success: true,
            },
            HistoryEntry {
                sql: "update orders set total = 0".into(),
                connection: "dev".into(),
                at: 1_699_999_000,
                duration_ms: 2,
                success: false,
            },
        ];
        let refs: Vec<&HistoryEntry> = entries.iter().collect();
        let rendered = render_to_string(80, 8, |frame| {
            render_history_page(frame, frame.area(), &refs, 0, 0, &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }
}
