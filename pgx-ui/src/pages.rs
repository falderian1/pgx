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

    pub fn prev(self) -> PanelTab {
        self.next()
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

use pgx_db::connections::SavedConnection;

/// Form field labels, in order. The row after the fields is Save.
pub const CONN_FIELDS: [&str; 8] = [
    "url", "name", "host", "port", "user", "database", "sslmode", "password",
];
/// Field indices, so the url row can be added without shifting magic numbers.
pub const CONN_URL: usize = 0;
pub const CONN_NAME: usize = 1;
pub const CONN_HOST: usize = 2;
pub const CONN_PORT: usize = 3;
pub const CONN_USER: usize = 4;
pub const CONN_DB: usize = 5;
pub const CONN_SSL: usize = 6;
pub const CONN_PASSWORD: usize = 7;
/// Selected-row index of the Save row in the connection form.
pub const CONN_SAVE_ROW: usize = CONN_FIELDS.len();

/// Create/edit form state for a saved connection.
#[derive(Debug, Clone)]
pub struct ConnectionForm {
    /// Original entry name when editing, `None` when creating.
    pub editing: Option<String>,
    pub values: [String; 8],
    /// 0..=7 fields, 8 = Save.
    pub selected: usize,
    pub typing: bool,
}

impl Default for ConnectionForm {
    fn default() -> Self {
        Self::blank()
    }
}

impl ConnectionForm {
    pub fn blank() -> Self {
        Self {
            editing: None,
            values: [
                String::new(),
                String::new(),
                "localhost".into(),
                "5432".into(),
                String::new(),
                String::new(),
                "prefer".into(),
                String::new(),
            ],
            selected: CONN_URL,
            typing: false,
        }
    }

    pub fn from_saved(entry: &SavedConnection) -> Self {
        Self {
            editing: Some(entry.name.clone()),
            values: [
                String::new(),
                entry.name.clone(),
                entry.host.clone(),
                entry.port.to_string(),
                entry.user.clone(),
                entry.dbname.clone(),
                entry.sslmode.label().to_owned(),
                entry.password.clone().unwrap_or_default(),
            ],
            selected: CONN_URL,
            typing: false,
        }
    }

    pub fn move_field(&mut self, down: bool) {
        self.selected = if down {
            (self.selected + 1).min(CONN_SAVE_ROW)
        } else {
            self.selected.saturating_sub(1)
        };
    }

    /// Parse the `url` row into the other fields. Accepts a bare
    /// `user:pass@host:port/db` too, and clears the row on success.
    pub fn apply_url(&mut self) -> Result<(), String> {
        let url = self.values[CONN_URL].trim().to_owned();
        if url.is_empty() {
            return Err("url is empty".into());
        }
        let url = if url.contains("://") {
            url
        } else {
            format!("postgres://{url}")
        };
        let config =
            pgx_db::config::ConnectionConfig::from_url(&url).map_err(|error| error.to_string())?;
        if config.host.trim().is_empty() {
            return Err("url: host is missing".into());
        }
        let derived_name = if config.dbname.trim().is_empty() {
            config.host.clone()
        } else {
            config.dbname.clone()
        };
        self.values[CONN_HOST] = config.host;
        self.values[CONN_PORT] = config.port.to_string();
        self.values[CONN_USER] = config.user;
        self.values[CONN_DB] = config.dbname.clone();
        self.values[CONN_SSL] = config.sslmode.label().to_owned();
        self.values[CONN_PASSWORD] = config.password.unwrap_or_default();
        if self.values[CONN_NAME].trim().is_empty() {
            self.values[CONN_NAME] = derived_name;
        }
        self.values[CONN_URL].clear();
        Ok(())
    }

    /// Password-free URL preview shown dimly when the url row is empty.
    pub fn derived_url(&self) -> String {
        let user = self.values[CONN_USER].trim();
        let host = self.values[CONN_HOST].trim();
        let port = self.values[CONN_PORT].trim();
        let db = self.values[CONN_DB].trim();
        format!(
            "postgres://{}@{}:{}/{}?sslmode={}",
            user, host, port, db, self.values[CONN_SSL]
        )
    }

    pub fn to_saved(&self) -> Result<SavedConnection, String> {
        let port: u16 = self.values[CONN_PORT]
            .trim()
            .parse()
            .map_err(|_| format!("port: {} is not a number", self.values[CONN_PORT]))?;
        let sslmode =
            pgx_db::config::SslMode::parse(self.values[CONN_SSL].trim()).map_err(|_| {
                format!(
                    "sslmode: {} (disable|prefer|require|verify-full)",
                    self.values[CONN_SSL]
                )
            })?;
        let password = self.values[CONN_PASSWORD].trim();
        SavedConnection::new(
            &self.values[CONN_NAME],
            &self.values[CONN_HOST],
            port,
            &self.values[CONN_USER],
            if password.is_empty() {
                None
            } else {
                Some(password.to_owned())
            },
            &self.values[CONN_DB],
            sslmode,
        )
    }
}

/// `user@host:port/db` handle from a masked connection label.
pub fn handle_from_label(label: &str) -> String {
    label
        .strip_prefix("postgres://")
        .unwrap_or(label)
        .replace(":***", "")
}

fn entry_line(entry: &SavedConnection, current_handle: &str, connected: bool) -> String {
    let mark = if connected && entry.handle() == current_handle {
        "●"
    } else {
        "○"
    };
    format!(
        "{mark} {:<16} {}@{}:{}/{}",
        entry.name, entry.user, entry.host, entry.port, entry.dbname
    )
}

/// Sidebar values shown on the Connections page.
#[derive(Debug, Clone, Copy)]
pub struct ConnectionsSidebarView<'a> {
    pub entries: &'a [SavedConnection],
    pub selected: usize,
    pub current_handle: &'a str,
    pub connected: bool,
    pub focused: bool,
}

/// Connections sidebar: saved entries, live one marked.
pub fn render_connections_sidebar(
    frame: &mut Frame<'_>,
    area: Rect,
    view: ConnectionsSidebarView<'_>,
    theme: &Theme,
) {
    let ConnectionsSidebarView {
        entries,
        selected,
        current_handle,
        connected,
        focused,
    } = view;
    let inner = block("connections", focused, theme).inner(area);
    frame.render_widget(block("connections", focused, theme), area);
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new("no saved connections\n press n to create one"),
            inner,
        );
        return;
    }
    let mut lines: Vec<Line<'static>> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let style = if index == selected {
                Style::new().bg(theme.accent()).fg(theme.background())
            } else {
                Style::new().fg(theme.foreground())
            };
            Line::from(Span::styled(
                format!(" {}", entry_line(entry, current_handle, connected)),
                style,
            ))
        })
        .collect();
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " n new · e edit · d delete",
        Style::new().fg(theme.muted()),
    )));
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Main values shown on the Connections page.
#[derive(Debug, Clone, Copy)]
pub struct ConnectionsView<'a> {
    pub entries: &'a [SavedConnection],
    pub selected: usize,
    pub current_label: &'a str,
    pub txn: &'a str,
    pub read_only: bool,
    pub connected: bool,
}

/// Connections main: current connection + saved list.
pub fn render_connections(
    frame: &mut Frame<'_>,
    area: Rect,
    view: ConnectionsView<'_>,
    theme: &Theme,
) {
    let ConnectionsView {
        entries,
        selected,
        current_label,
        txn,
        read_only,
        connected,
    } = view;
    let title = "connections — Enter connect · n new · e edit · d delete";
    let inner = block(title, false, theme).inner(area);
    frame.render_widget(block(title, false, theme), area);
    let dot = if connected { "●" } else { "○" };
    let dot_color = if connected {
        theme.color("#73C991")
    } else {
        theme.muted()
    };
    let current_handle = handle_from_label(current_label);
    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!("{dot} "), Style::new().fg(dot_color)),
            Span::styled(
                format!("current: {current_label}"),
                Style::new().fg(theme.foreground()),
            ),
        ]),
        Line::from(Span::styled(
            format!(
                "  transaction: {txn} · read-only: {}",
                if read_only { "yes" } else { "no" }
            ),
            Style::new().fg(theme.muted()),
        )),
        Line::from(""),
    ];
    if entries.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (no saved connections — press n to create one)",
            Style::new().fg(theme.muted()),
        )));
    } else {
        for (index, entry) in entries.iter().enumerate() {
            let text = format!("  {}", entry_line(entry, &current_handle, connected));
            let style = if index == selected {
                Style::new().bg(theme.accent()).fg(theme.background())
            } else {
                Style::new().fg(theme.foreground())
            };
            lines.push(Line::from(Span::styled(text, style)));
        }
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  Enter connect · n new · e edit · d delete twice · r reconnect",
        Style::new().fg(theme.muted()),
    )));
    lines.push(Line::from(Span::styled(
        "  :conn add <url> · :connect <url> · :conn remove <name>",
        Style::new().fg(theme.muted()),
    )));
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Connection create/edit form (replaces the Connections main area).
pub fn render_connection_form(
    frame: &mut Frame<'_>,
    area: Rect,
    form: &ConnectionForm,
    theme: &Theme,
) {
    let title = if form.editing.is_some() {
        "edit connection — j/k field · i edit · Enter done · Esc cancel"
    } else {
        "new connection — j/k field · i edit · Enter done · Esc cancel"
    };
    let inner = block(title, true, theme).inner(area);
    frame.render_widget(block(title, true, theme), area);
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (index, label) in CONN_FIELDS.iter().enumerate() {
        let selected = index == form.selected;
        let marker = if selected { "▸" } else { " " };
        let mut value = form.values[index].clone();
        let mut muted = false;
        if index == CONN_PASSWORD && !(selected && form.typing) {
            value = "•".repeat(value.chars().count().min(16));
        }
        if index == CONN_URL && value.is_empty() && !(selected && form.typing) {
            value = if form.values[CONN_USER].trim().is_empty() {
                "postgres://user:pass@host:5432/db?sslmode=prefer".to_owned()
            } else {
                form.derived_url()
            };
            muted = true;
        }
        if selected && form.typing {
            value.push('▏');
        }
        let text = format!(" {marker} {label:<10} {value}");
        let style = if selected {
            Style::new().bg(theme.accent()).fg(theme.background())
        } else if muted {
            Style::new().fg(theme.muted())
        } else {
            Style::new().fg(theme.foreground())
        };
        lines.push(Line::from(Span::styled(text, style)));
    }
    let save_selected = form.selected == CONN_SAVE_ROW;
    let save_style = if save_selected {
        Style::new().bg(theme.accent()).fg(theme.background())
    } else {
        Style::new().fg(theme.muted())
    };
    lines.push(Line::from(Span::styled("  [ save ]", save_style)));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  type or paste postgres://… on url, Enter fills the fields",
        Style::new().fg(theme.muted()),
    )));
    lines.push(Line::from(Span::styled(
        "  connections.toml is 0600 · empty password falls back to .pgpass",
        Style::new().fg(theme.muted()),
    )));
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
    fn connections_snapshot() {
        use super::{
            ConnectionsSidebarView, ConnectionsView, render_connections, render_connections_sidebar,
        };
        use pgx_db::config::SslMode;
        use pgx_db::connections::SavedConnection;
        let entries = vec![
            SavedConnection::new(
                "dev",
                "localhost",
                5432,
                "ada",
                None,
                "app",
                SslMode::Prefer,
            )
            .unwrap(),
            SavedConnection::new(
                "prod",
                "db.internal",
                5433,
                "bob",
                None,
                "app",
                SslMode::Require,
            )
            .unwrap(),
        ];
        let rendered = render_to_string(70, 10, |frame| {
            render_connections(
                frame,
                frame.area(),
                ConnectionsView {
                    entries: &entries,
                    selected: 1,
                    current_label: "postgres://ada@localhost:5432/app",
                    txn: "idle",
                    read_only: false,
                    connected: true,
                },
                &Theme::default(),
            );
        });
        insta::assert_snapshot!(rendered);
        let rendered = render_to_string(30, 6, |frame| {
            render_connections_sidebar(
                frame,
                frame.area(),
                ConnectionsSidebarView {
                    entries: &entries,
                    selected: 0,
                    current_handle: "ada@localhost:5432/app",
                    connected: true,
                    focused: false,
                },
                &Theme::default(),
            );
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn connection_form_snapshot() {
        use super::{CONN_NAME, CONN_PASSWORD, CONN_USER, ConnectionForm, render_connection_form};
        let mut form = ConnectionForm::blank();
        form.values[CONN_NAME] = "dev".into();
        form.values[CONN_USER] = "ada".into();
        form.values[CONN_PASSWORD] = "secret".into();
        form.selected = CONN_PASSWORD;
        let rendered = render_to_string(70, 14, |frame| {
            render_connection_form(frame, frame.area(), &form, &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }

    #[test]
    fn form_url_fills_fields_and_derives_name() {
        use super::{
            CONN_DB, CONN_HOST, CONN_NAME, CONN_PASSWORD, CONN_PORT, CONN_SSL, CONN_URL, CONN_USER,
            ConnectionForm,
        };
        let mut form = ConnectionForm::blank();
        form.values[CONN_URL] = "postgres://bob:secret@db.internal:5433/app?sslmode=require".into();
        form.apply_url().expect("valid url");
        assert_eq!(form.values[CONN_NAME], "app");
        assert_eq!(form.values[CONN_HOST], "db.internal");
        assert_eq!(form.values[CONN_PORT], "5433");
        assert_eq!(form.values[CONN_USER], "bob");
        assert_eq!(form.values[CONN_DB], "app");
        assert_eq!(form.values[CONN_SSL], "require");
        assert_eq!(form.values[CONN_PASSWORD], "secret");
        assert_eq!(form.values[CONN_URL], "");
        assert_eq!(
            form.derived_url(),
            "postgres://bob@db.internal:5433/app?sslmode=require"
        );
        // A bare authority:port/db is accepted too.
        form.values[CONN_URL] = "eve@db2:5432/app2".into();
        form.apply_url().expect("bare url");
        assert_eq!(form.values[CONN_HOST], "db2");
        assert_eq!(form.values[CONN_USER], "eve");
        // An explicitly typed name is kept.
        form.values[CONN_NAME] = "kept".into();
        form.values[CONN_URL] = "postgres://eve@db3/app3".into();
        form.apply_url().expect("valid url");
        assert_eq!(form.values[CONN_NAME], "kept");
    }

    #[test]
    fn form_url_rejects_missing_host() {
        use super::{CONN_URL, ConnectionForm};
        let mut form = ConnectionForm::blank();
        form.values[CONN_URL] = "postgres://".into();
        assert!(form.apply_url().is_err());
        form.values[CONN_URL] = String::new();
        assert!(form.apply_url().is_err());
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
