//! Top page tabs (SQL / History / Connections / Settings) and the
//! per-page sidebar/main widgets. VS Code-style: page tabs sit above
//! everything; the SQL page keeps sidebar + editor + bottom panel,
//! the other pages swap sidebar and main content.

use crate::theme::Theme;
use pgx_db::history::HistoryEntry;
use pgx_edit::highlight::{TokenKind, lex};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// One top-level page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Sql,
    History,
    Connections,
    Settings,
    Schema,
}

impl Page {
    pub const ALL: [Page; 5] = [
        Page::Sql,
        Page::History,
        Page::Connections,
        Page::Settings,
        Page::Schema,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Page::Sql => "Query",
            Page::History => "History",
            Page::Connections => "Connections",
            Page::Settings => "Settings",
            Page::Schema => "Schema",
        }
    }

    pub fn next(self) -> Page {
        let index = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

const BRAND: &str = " pgx ";

fn tab_width(page: Page) -> u16 {
    UnicodeWidthStr::width(page.label()) as u16 + 2
}

/// Which page tab contains `x` on the tab-bar row, if any.
pub fn page_at(area: Rect, x: u16, y: u16) -> Option<Page> {
    if y < area.y || y >= area.y + area.height || x < area.x || x >= area.x + area.width {
        return None;
    }
    let mut start = area.x + UnicodeWidthStr::width(BRAND) as u16;
    for page in Page::ALL {
        let width = tab_width(page);
        if x >= start && x < start + width {
            return Some(page);
        }
        start += width;
    }
    None
}

/// Render the top page-tab bar in VS Code tab style: the active tab sits on
/// the editor background with a bottom underline, inactive tabs on the bar.
pub fn render_tabs(frame: &mut Frame<'_>, area: Rect, active: Page, theme: &Theme) {
    frame
        .buffer_mut()
        .set_style(area, Style::new().bg(theme.sidebar()));
    let top = Rect {
        x: area.x,
        y: area.y,
        width: area.width,
        height: 1.min(area.height),
    };
    if top.height == 0 {
        return;
    }
    let mut spans = vec![Span::styled(
        BRAND.to_owned(),
        Style::new()
            .fg(theme.accent_text())
            .bg(theme.sidebar())
            .add_modifier(Modifier::BOLD),
    )];
    let mut left = UnicodeWidthStr::width(BRAND) as u16;
    let mut active_span = (0u16, 0u16);
    for page in Page::ALL {
        let label = page.label();
        let width = UnicodeWidthStr::width(label) as u16 + 2;
        let start = left;
        left += width;
        if page == active {
            active_span = (start, width);
            spans.push(Span::styled(
                format!(" {label} "),
                Style::new()
                    .fg(theme.foreground())
                    .bg(theme.background())
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                format!(" {label} "),
                Style::new().fg(theme.muted()).bg(theme.sidebar()),
            ));
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(theme.sidebar())),
        top,
    );
    render_right(
        frame,
        top,
        left,
        "space menu · : commands",
        Style::new().fg(theme.muted()).bg(theme.sidebar()),
    );
    if area.height >= 2 && active_span.1 > 0 {
        let row = Rect {
            x: area.x,
            y: area.y + 1,
            width: area.width,
            height: 1,
        };
        let before = active_span.0.saturating_sub(area.x).min(area.width) as usize;
        let after = (area.width as usize).saturating_sub(before + active_span.1 as usize);
        let spans = vec![
            Span::styled(" ".repeat(before), Style::new().bg(theme.sidebar())),
            Span::styled(
                "─".repeat(active_span.1 as usize),
                Style::new().fg(theme.accent()).bg(theme.background()),
            ),
            Span::styled(" ".repeat(after), Style::new().bg(theme.sidebar())),
        ];
        frame.render_widget(Paragraph::new(Line::from(spans)), row);
    }
}

fn render_right(frame: &mut Frame<'_>, area: Rect, left: u16, text: &str, style: Style) {
    let width = UnicodeWidthStr::width(text) as u16 + 2;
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
        .border_type(theme.border_type())
        .title(title.to_owned())
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()).bg(theme.background()))
}

fn sidebar_block(title: &str, focused: bool, theme: &Theme) -> Block<'static> {
    let border = if focused {
        theme.accent()
    } else {
        theme.border()
    };
    Block::default()
        .borders(Borders::ALL)
        .border_type(theme.border_type())
        .title(title.to_owned())
        .border_style(Style::new().fg(border))
        .style(Style::new().fg(theme.foreground()).bg(theme.sidebar()))
}

fn render_block(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    focused: bool,
    theme: &Theme,
) -> Rect {
    let widget = block(title, focused, theme);
    let inner = widget.inner(area);
    frame.render_widget(widget, area);
    inner
}

fn render_sidebar_block(
    frame: &mut Frame<'_>,
    area: Rect,
    title: &str,
    focused: bool,
    theme: &Theme,
) -> Rect {
    let widget = sidebar_block(title, focused, theme);
    let inner = widget.inner(area);
    frame.render_widget(widget, area);
    inner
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
            PanelTab::Results => "DATA",
            PanelTab::Output => "MESSAGES",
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
        let label = tab.label();
        left += UnicodeWidthStr::width(label) as u16 + 2;
        if tab == active {
            spans.push(Span::styled(
                "▌",
                Style::new().fg(theme.accent_text()).bg(theme.sidebar()),
            ));
            spans.push(Span::styled(
                format!("{label} "),
                Style::new()
                    .fg(theme.foreground())
                    .bg(theme.sidebar())
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                format!(" {label} "),
                Style::new().fg(theme.muted()).bg(theme.sidebar()),
            ));
        }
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
    if y != area.y || x < area.x || x >= area.x + area.width {
        return None;
    }
    let mut start = area.x;
    for tab in [PanelTab::Results, PanelTab::Output] {
        let width = UnicodeWidthStr::width(tab.label()) as u16 + 2;
        if x >= start && x < start + width {
            return Some(tab);
        }
        start += width;
    }
    None
}

// ---------------------------------------------------------------- settings

pub const SETTING_COUNT: usize = 10;

pub fn setting_names() -> [&'static str; SETTING_COUNT] {
    [
        "Theme",
        "Sidebar width",
        "Editor / results split",
        "Read-only",
        "Confirm dangerous",
        "Zebra stripes",
        "Row numbers",
        "Casual editing",
        "Design",
        "Compact density",
    ]
}

#[allow(clippy::too_many_arguments)]
fn settings_rows(
    theme_name: &str,
    tree_width: f32,
    editor_height: f32,
    read_only: bool,
    confirm_dangerous: bool,
    zebra: bool,
    row_numbers: bool,
    casual: bool,
    design: &str,
    compact: bool,
) -> Vec<(&'static str, String, &'static str)> {
    vec![
        (
            "Theme",
            theme_name.to_owned(),
            "built-in themes · :themes gallery · :theme edit|import · :design beacon|atrium|velvet",
        ),
        (
            "Sidebar width",
            format!("{}%", (tree_width * 100.0) as u16),
            "schema panel share of width (h/l adjust, drag border)",
        ),
        (
            "Editor / results split",
            format!("editor {}%", (editor_height * 100.0) as u16),
            "editor share above results (h/l adjust, drag border)",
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
        (
            "Zebra stripes",
            if zebra { "[x] on" } else { "[ ] off" }.into(),
            "alternate row background in the results grid",
        ),
        (
            "Row numbers",
            if row_numbers { "[x] on" } else { "[ ] off" }.into(),
            "sticky row-number gutter in the results grid",
        ),
        (
            "Casual editing",
            if casual { "[x] on" } else { "[ ] off" }.into(),
            "type directly in the editor; off = Helix modal keymap",
        ),
        (
            "Design",
            design.to_owned(),
            "cycle beacon / atrium / velvet presets; :designs previews live",
        ),
        (
            "Compact density",
            if compact { "[x] on" } else { "[ ] off" }.into(),
            "hide the hint bar to give the work area one extra row",
        ),
    ]
}

/// Values shown on the Settings page.
#[derive(Debug, Clone, Copy)]
pub struct SettingsView<'a> {
    pub theme_name: &'a str,
    pub tree_width: f32,
    pub editor_height: f32,
    pub read_only: bool,
    pub confirm_dangerous: bool,
    pub zebra: bool,
    pub row_numbers: bool,
    pub casual: bool,
    pub design: &'a str,
    pub compact: bool,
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
        view.zebra,
        view.row_numbers,
        view.casual,
        view.design,
        view.compact,
    );
    let selected = view.selected;
    let title = "settings · saved to config.toml";
    let inner = render_block(frame, area, title, focused, theme);
    let mut lines = Vec::new();
    for (index, (name, value, desc)) in rows.iter().enumerate() {
        let marker = if index == selected { "▸ " } else { "  " };
        let mut spans = vec![
            Span::styled(marker.to_owned(), Style::new().fg(theme.accent_text())),
            Span::styled(pad_right(name, 24), Style::new().fg(theme.foreground())),
            Span::styled(value.clone(), Style::new().fg(theme.accent_text())),
        ];
        if index == selected {
            for span in &mut spans {
                span.style = span.style.bg(theme.sidebar());
            }
        }
        lines.push(Line::from(spans));
        lines.push(Line::from(Span::styled(
            format!(
                "    {}",
                truncate(desc, usize::from(inner.width).saturating_sub(4))
            ),
            Style::new().fg(theme.muted()),
        )));
    }
    let visible = usize::from(inner.height).max(1);
    let selected_line = selected.min(rows.len().saturating_sub(1)) * 2;
    let top = if selected_line + 2 > visible {
        (selected_line + 2 - visible).min(lines.len().saturating_sub(visible))
    } else {
        0
    };
    frame.render_widget(
        Paragraph::new(lines).scroll((top.min(u16::MAX as usize) as u16, 0)),
        inner,
    );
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
        "{mark} {} {}@{}:{}/{}",
        pad_right(&entry.name, 16),
        entry.user,
        entry.host,
        entry.port,
        entry.dbname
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
    /// A create/edit form owns the cursor; the saved-list cursor is hidden.
    pub editing: bool,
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
        editing,
    } = view;
    let inner = render_sidebar_block(frame, area, "connections", focused, theme);
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new("no saved connections\npress n to create one")
                .style(Style::new().fg(theme.muted()).bg(theme.sidebar()))
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let row_width = usize::from(inner.width).saturating_sub(1);
    let list_height = usize::from(inner.height).saturating_sub(2).max(1);
    let start = if selected >= list_height {
        (selected - list_height + 1).min(entries.len().saturating_sub(list_height))
    } else {
        0
    };
    let mut lines: Vec<Line<'static>> = entries
        .iter()
        .enumerate()
        .skip(start)
        .take(list_height)
        .map(|(index, entry)| {
            let style = if editing {
                Style::new().fg(theme.muted()).bg(theme.sidebar())
            } else if index == selected {
                Style::new()
                    .bg(theme.accent())
                    .fg(theme.on_accent())
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(theme.foreground()).bg(theme.sidebar())
            };
            Line::from(Span::styled(
                format!(
                    " {}",
                    truncate(&entry_line(entry, current_handle, connected), row_width)
                ),
                style,
            ))
        })
        .collect();
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        truncate(
            if editing {
                " form open · Esc cancels"
            } else {
                " n new · e edit · d delete"
            },
            usize::from(inner.width),
        ),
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
    let title = "connections";
    let inner = render_block(frame, area, title, false, theme);
    let dot = if connected { "●" } else { "○" };
    let dot_color = if connected {
        theme.success()
    } else {
        theme.muted()
    };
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
    } else if let Some(entry) = entries.get(selected) {
        let label = Style::new().fg(theme.muted());
        let value = Style::new().fg(theme.foreground());
        let password = if entry.password.as_deref().is_some_and(|p| !p.is_empty()) {
            "stored".to_owned()
        } else {
            "not stored (uses .pgpass / PGPASSWORD)".to_owned()
        };
        let live = connected && entry.handle() == handle_from_label(current_label);
        let mut title_spans = vec![
            Span::styled("  selected  ", label),
            Span::styled(
                entry.name.clone(),
                Style::new()
                    .fg(theme.accent_text())
                    .add_modifier(Modifier::BOLD),
            ),
        ];
        if live {
            title_spans.push(Span::styled(
                " live ",
                Style::new()
                    .bg(theme.success())
                    .fg(theme.on_success())
                    .add_modifier(Modifier::BOLD),
            ));
        }
        lines.push(Line::from(title_spans));
        let fields = [
            ("host", format!("{}:{}", entry.host, entry.port)),
            ("user", entry.user.clone()),
            ("database", entry.dbname.clone()),
            ("sslmode", entry.sslmode.label().to_owned()),
            ("password", password),
            ("handle", entry.handle()),
        ];
        for (name, text) in fields {
            lines.push(Line::from(vec![
                Span::styled(format!("  {} ", pad_right(name, 10)), label),
                Span::styled(text, value),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "  Enter connect · e edit · d delete · n new",
            Style::new().fg(theme.muted()),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "  :conn add <url> · :connect <url> · :conn remove <name>",
        Style::new().fg(theme.muted()),
    )));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

/// Connection create/edit form (replaces the Connections main area).
pub fn render_connection_form(
    frame: &mut Frame<'_>,
    area: Rect,
    form: &ConnectionForm,
    theme: &Theme,
) {
    let title = if form.editing.is_some() {
        "edit connection"
    } else {
        "new connection"
    };
    let inner = render_block(frame, area, title, true, theme);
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
        let text = format!(" {marker} {} {value}", pad_right(label, 10));
        let style = if selected {
            Style::new()
                .bg(theme.accent())
                .fg(theme.on_accent())
                .add_modifier(Modifier::BOLD)
        } else if muted {
            Style::new().fg(theme.muted())
        } else {
            Style::new().fg(theme.foreground())
        };
        lines.push(Line::from(Span::styled(text, style)));
    }
    let save_selected = form.selected == CONN_SAVE_ROW;
    let save_style = if save_selected {
        Style::new()
            .bg(theme.accent())
            .fg(theme.on_accent())
            .add_modifier(Modifier::BOLD)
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
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

// ------------------------------------------------------------------ history

fn time_of_day(epoch_secs: u64) -> String {
    format!(
        "{:02}:{:02} UTC",
        (epoch_secs / 3600) % 24,
        (epoch_secs / 60) % 60
    )
}

fn pad_right(text: &str, width: usize) -> String {
    let mut out = text.to_owned();
    let used = UnicodeWidthStr::width(text);
    if used < width {
        out.push_str(&" ".repeat(width - used));
    }
    out
}

fn truncate(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    if max == 0 {
        return String::new();
    }
    if UnicodeWidthStr::width(flat.as_str()) <= max {
        return flat;
    }
    let budget = max - 1;
    let mut out = String::new();
    let mut used = 0;
    for ch in flat.chars() {
        let width = ch.width().unwrap_or(0);
        if used + width > budget {
            break;
        }
        out.push(ch);
        used += width;
    }
    out.push('…');
    out
}

/// History sidebar: newest statements first, `/` query in the title.
pub fn render_history_sidebar(
    frame: &mut Frame<'_>,
    area: Rect,
    entries: &[&HistoryEntry],
    selected: usize,
    title: &str,
    focused: bool,
    theme: &Theme,
) {
    let inner = render_sidebar_block(frame, area, title, focused, theme);
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new("no history yet\nrun Alt-Enter to execute")
                .style(Style::new().fg(theme.muted()).bg(theme.sidebar()))
                .wrap(Wrap { trim: true }),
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
                Style::new()
                    .bg(theme.accent())
                    .fg(theme.on_accent())
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(theme.foreground()).bg(theme.sidebar())
            };
            let marker = if entry.pinned { "★ " } else { " " };
            Line::from(Span::styled(
                format!("{marker}{}", truncate(&entry.sql, width.saturating_sub(2))),
                style,
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
    crate::scroll::render_vertical(frame, area, start, visible, entries.len(), theme);
}

/// History main: detail view for the selected sidebar entry, not a second list.
pub fn render_history_page(
    frame: &mut Frame<'_>,
    area: Rect,
    entries: &[&HistoryEntry],
    selected: usize,
    top: usize,
    theme: &Theme,
) {
    let title = "history detail";
    let inner = render_block(frame, area, title, false, theme);
    if entries.is_empty() {
        frame.render_widget(
            Paragraph::new("no history yet — run a statement with Alt-Enter")
                .style(Style::new().fg(theme.muted()))
                .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let entry = entries.get(selected).or_else(|| entries.first()).copied();
    let Some(entry) = entry else {
        return;
    };
    let (badge, badge_color) = if entry.success {
        ("✓ succeeded", theme.success())
    } else {
        ("✗ failed", theme.error())
    };
    let pinned = if entry.pinned { "  ·  ★ pinned" } else { "" };
    let mut header_spans = vec![
        Span::styled(
            format!(" {badge}"),
            Style::new().fg(badge_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                "  ·  {} ms  ·  {}{pinned}",
                entry.duration_ms,
                time_of_day(entry.at)
            ),
            Style::new().fg(theme.muted()),
        ),
    ];
    if let Some(rows) = entry.rows {
        header_spans.push(Span::styled(
            format!("  ·  {rows} rows"),
            Style::new().fg(theme.muted()),
        ));
    }
    let mut lines = vec![Line::from(header_spans)];
    if let Some(error) = entry.error.as_deref() {
        let wrap = (inner.width as usize).saturating_sub(4).max(8);
        for line in wrap_sql(error, wrap) {
            lines.push(Line::from(vec![
                Span::styled("  error  ", Style::new().fg(theme.error())),
                Span::styled(line, Style::new().fg(theme.error())),
            ]));
        }
    }
    lines.push(Line::from(""));
    let wrap_width = (inner.width as usize).saturating_sub(4).max(8);
    for sql_line in wrap_sql(&entry.sql, wrap_width) {
        let mut spans = vec![Span::styled("  ", Style::new())];
        spans.extend(highlight_sql_spans(&sql_line, theme));
        lines.push(Line::from(spans));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(" connection  ", Style::new().fg(theme.muted())),
        Span::styled(
            truncate(&entry.connection, (inner.width as usize).saturating_sub(15)),
            Style::new().fg(theme.foreground()),
        ),
    ]));
    let total = lines.len();
    frame.render_widget(
        Paragraph::new(lines).scroll((top.min(u16::MAX as usize) as u16, 0)),
        inner,
    );
    crate::scroll::render_vertical(frame, area, top, usize::from(inner.height), total, theme);
}

fn highlight_sql_spans(line: &str, theme: &Theme) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for token in lex(line) {
        let text = line[token.start..token.end].to_owned();
        let style = match token.kind {
            TokenKind::Keyword => Style::new().fg(theme.keyword()),
            TokenKind::String => Style::new().fg(theme.string()),
            TokenKind::Number => Style::new().fg(theme.number()),
            TokenKind::Comment => Style::new().fg(theme.comment()),
            TokenKind::Function => Style::new().fg(theme.function()),
            TokenKind::Identifier => Style::new().fg(theme.foreground()),
            TokenKind::Punctuation | TokenKind::Whitespace => Style::new().fg(theme.muted()),
        };
        spans.push(Span::styled(text, style));
    }
    if spans.is_empty() {
        spans.push(Span::styled(
            String::new(),
            Style::new().fg(theme.foreground()),
        ));
    }
    spans
}

/// Wrap each SQL line to `width` display cells, preferring spaces for long lines.
fn wrap_sql(sql: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut out = Vec::new();
    for raw in sql.lines() {
        if UnicodeWidthStr::width(raw) <= width {
            out.push(raw.to_owned());
            continue;
        }
        let mut rest = raw;
        while UnicodeWidthStr::width(rest) > width {
            let mut used = 0;
            let mut cut = rest.len();
            let mut last_space = None;
            for (index, ch) in rest.char_indices() {
                let ch_width = ch.width().unwrap_or(0);
                if used + ch_width > width {
                    cut = index;
                    break;
                }
                used += ch_width;
                if ch == ' ' {
                    last_space = Some(index);
                }
            }
            if cut == 0 {
                cut = rest
                    .chars()
                    .next()
                    .map(char::len_utf8)
                    .unwrap_or(rest.len());
            }
            let mut split = cut;
            if let Some(pos) = last_space
                && pos > 0
                && UnicodeWidthStr::width(&rest[..pos]) > width / 3
            {
                split = pos;
            }
            out.push(rest[..split].trim_end().to_owned());
            rest = rest[split..].trim_start();
        }
        out.push(rest.to_owned());
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        Page, PanelTab, page_at, panel_tab_at, render_history_page, render_settings, render_tabs,
    };
    use crate::{testing::render_to_string, theme::Theme};
    use pgx_db::history::HistoryEntry;
    use ratatui::layout::Rect;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn history_truncate_and_wrap_use_display_width() {
        let cut = super::truncate("漢字かな", 4);
        assert_eq!(UnicodeWidthStr::width(cut.as_str()), 3);
        assert!(cut.ends_with('…'));
        assert_eq!(
            super::wrap_sql("漢字かな漢字", 4),
            vec!["漢字", "かな", "漢字"]
        );
        let combining = super::wrap_sql("e\u{0301}x", 1);
        assert_eq!(combining, vec!["e\u{0301}", "x"]);
    }

    #[test]
    fn page_at_maps_tab_spans() {
        let area = Rect::new(0, 0, 100, 1);
        assert_eq!(page_at(area, 2, 0), None);
        assert_eq!(page_at(area, 6, 0), Some(Page::Sql));
        assert_eq!(page_at(area, 15, 0), Some(Page::History));
        assert_eq!(page_at(area, 25, 0), Some(Page::Connections));
        assert_eq!(page_at(area, 38, 0), Some(Page::Settings));
        assert_eq!(page_at(area, 6, 1), None);
    }

    #[test]
    fn panel_tab_at_maps_spans() {
        let area = Rect::new(0, 5, 100, 1);
        assert_eq!(panel_tab_at(area, 1, 5), Some(PanelTab::Results));
        assert_eq!(panel_tab_at(area, 7, 5), Some(PanelTab::Output));
        assert_eq!(panel_tab_at(area, 20, 5), None);
    }

    #[test]
    fn active_page_tab_uses_bottom_border_below_text() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        use ratatui::style::Modifier;

        let mut term = Terminal::new(TestBackend::new(60, 2)).unwrap();
        let theme = Theme::default();
        term.draw(|frame| {
            render_tabs(frame, frame.area(), Page::Sql, &theme);
        })
        .unwrap();
        let buffer = term.backend().buffer();
        let mut row = String::new();
        for x in 0..buffer.area.width {
            row.push_str(buffer[(x, 0)].symbol());
        }
        assert!(!row.contains('▌'), "left marker should be gone: {row}");
        let active = &buffer[(6, 0)];
        assert_eq!(active.symbol(), "Q");
        assert!(!active.modifier.contains(Modifier::UNDERLINED));
        assert_eq!(active.fg, theme.foreground());
        // Bottom border sits on the padding row under the active tab.
        let border = &buffer[(6, 1)];
        assert_eq!(border.symbol(), "─");
        assert_eq!(border.fg, theme.accent());
        assert_eq!(buffer[(1, 1)].symbol(), " ");
    }

    #[test]
    fn tabs_snapshot() {
        let rendered = render_to_string(80, 2, |frame| {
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
                    theme_name: "vscode",
                    tree_width: 0.20,
                    editor_height: 0.50,
                    read_only: false,
                    confirm_dangerous: true,
                    zebra: false,
                    row_numbers: false,
                    casual: false,
                    design: "custom",
                    compact: false,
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
                    editing: false,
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
                error: None,
                rows: None,
                pinned: false,
            },
            HistoryEntry {
                sql: "update orders set total = 0".into(),
                connection: "dev".into(),
                at: 1_699_999_000,
                duration_ms: 2,
                success: false,
                error: None,
                rows: None,
                pinned: false,
            },
        ];
        let refs: Vec<&HistoryEntry> = entries.iter().collect();
        let rendered = render_to_string(80, 8, |frame| {
            render_history_page(frame, frame.area(), &refs, 0, 0, &Theme::default());
        });
        insta::assert_snapshot!(rendered);
    }
}
