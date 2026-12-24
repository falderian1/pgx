//! Help screen generated from the keymap plus the app-level bindings.

use crate::theme::Theme;
use pgx_edit::keymap::Keymap;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use unicode_width::UnicodeWidthStr;

/// One help row: key sequence and description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpRow {
    pub keys: String,
    pub description: String,
}

/// Build help rows from the editor keymap plus fixed app bindings.
///
/// The keymap rows come from `all_bindings()`; app-level keys (pane focus,
/// run, picker, tabs, pager) are hardcoded because they live in the binary,
/// not the edit keymap. Keeping both in one list is what makes the screen
/// match reality: a snapshot test guards drift.
pub fn rows(keymap: &Keymap) -> Vec<HelpRow> {
    let mut rows: Vec<HelpRow> = vec![
        row("Space r", "run selection"),
        row("Space R", "run buffer"),
        row(
            "Space / Ctrl-Space",
            "which-key menu (Ctrl-Space while typing)",
        ),
        row("Alt-Enter", "run selection"),
        row("Enter / i (casual)", "start editing; Esc returns to idle"),
        row("Ctrl-w h/j/k/l", "focus pane"),
        row(
            "Shift ←/→ (editor)",
            "scroll wide lines horizontally; tree ←/→, results h/l",
        ),
        row("Ctrl-w z / Space z", "maximize / restore pane"),
        row("Tab / Shift-Tab", "next / previous pane"),
        row("Space q", "query page (editor)"),
        row("Space t", "schema tree"),
        row("Space d", "schema graph (tab)"),
        row("Space h", "history page"),
        row("Space s", "snippets picker"),
        row("Space e", "export CSV"),
        row("Space p", "pager"),
        row("Space c", "connections page"),
        row("Space ,", "settings page"),
        row("Alt-1..5", "switch page"),
        row(
            "Enter/n/e/d (conn.)",
            "connect / new / edit / delete connection",
        ),
        row(
            "D/R/t/y (conn.)",
            "duplicate / rename / test / copy connection handle",
        ),
        row(
            ":export / :copywizard",
            "export dialog / CSV import-export wizard",
        ),
        row(
            ":snippets manage / :keymap / :macro",
            "snippet manager / keymap editor / macro manager",
        ),
        row(":diff <a> <b>", "schema diff between two connections"),
        row(
            ":schema export file.svg",
            "export schema diagram as SVG or text",
        ),
        row(
            "y/n (dangerous SQL)",
            "confirm or cancel dangerous statement dialog",
        ),
        row("Esc (connecting)", "cancel background connection attempt"),
        row("S (results)", "restore original row order after sort"),
        row("z (results)", "fold / unfold active result block"),
        row("r/a (pager)", "toggle regex / case-sensitive pager search"),
        row(
            "[ / ] (results)",
            "previous / next result set (panel when single)",
        ),
        row("Space x", "toggle expanded"),
        row("Space n", "new tab"),
        row("Space w", "close tab"),
        row("Space 1-9", "switch to an existing tab"),
        row("Ctrl-x", "completion"),
        row("Ctrl-p", "command palette"),
        row(":", "command mode"),
        row("q", "quit"),
        row("Esc", "close overlay / back to SQL"),
        row("?", "this help"),
    ];
    rows.extend(keymap.all_bindings().into_iter().map(|(keys, command)| {
        row(
            &keys.iter().map(key_label).collect::<Vec<_>>().join(" "),
            command_label(&command),
        )
    }));
    rows
}

fn pad_right(text: &str, width: usize) -> String {
    let mut out = text.to_owned();
    let used = UnicodeWidthStr::width(text);
    if used < width {
        out.push_str(&" ".repeat(width - used));
    }
    out
}

/// Align descriptions to the widest key label, leaving room for descriptions
/// even in narrow terminals.
fn key_column_width(rows: &[HelpRow], area: Rect) -> usize {
    let widest = rows
        .iter()
        .map(|row| UnicodeWidthStr::width(row.keys.as_str()))
        .max()
        .unwrap_or(16)
        .max(16);
    widest.min(usize::from(area.width).saturating_sub(12).max(12))
}

fn row(keys: &str, description: &str) -> HelpRow {
    HelpRow {
        keys: keys.to_owned(),
        description: description.to_owned(),
    }
}

fn key_label(key: &pgx_edit::keymap::Key) -> String {
    use pgx_edit::keymap::Key;
    match key {
        Key::Char(ch) => ch.to_string(),
        Key::Ctrl(ch) => format!("Ctrl-{ch}"),
        Key::CtrlBackspace => "Ctrl-Backspace".into(),
        Key::CtrlDelete => "Ctrl-Delete".into(),
        Key::Alt(ch) => format!("Alt-{ch}"),
        Key::Enter => "Enter".into(),
        Key::Tab => "Tab".into(),
        Key::BackTab => "Shift-Tab".into(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Esc => "Esc".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Home => "Home".into(),
        Key::End => "End".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::ShiftLeft => "Shift-Left".into(),
        Key::ShiftRight => "Shift-Right".into(),
        Key::CtrlEnter => "Ctrl-Enter".into(),
        Key::AltEnter => "Alt-Enter".into(),
        Key::F12 => "F12".into(),
    }
}

fn command_label(command: &pgx_edit::command::Command) -> &'static str {
    use pgx_edit::{command::Command, mode::Mode, operator::Operator};
    match command {
        Command::Motion(_) => "move / extend selection",
        Command::Operator(op) => match op {
            Operator::Delete => "delete",
            Operator::Change => "change",
            Operator::Yank => "yank",
            Operator::Paste => "paste after",
            Operator::PasteBefore => "paste before",
            Operator::Indent => "indent",
            Operator::Outdent => "outdent",
            Operator::SwapCase => "swap case",
        },
        Command::Mode(Mode::Select) => "select mode",
        Command::Mode(Mode::Normal) => "normal mode",
        Command::Mode(Mode::Insert) => "insert mode",
        Command::InsertBefore => "insert before",
        Command::InsertAfter => "insert after",
        Command::InsertLineStart => "insert at line start",
        Command::InsertLineEnd => "insert at line end",
        Command::OpenBelow => "open line below",
        Command::OpenAbove => "open line above",
        Command::Undo => "undo",
        Command::Redo => "redo",
        Command::AwaitChar(_) => "wait for char",
        Command::InsertText(_) => "insert text",
        Command::DeleteBackward => "delete backward",
        Command::DeleteForward => "delete forward",
        Command::DeleteWordBackward => "delete word backward",
        Command::DeleteWordForward => "delete word forward",
        Command::DeleteLine => "delete line",
        Command::ClearEditor => "clear editor",
        Command::SearchStart => "search",
        Command::SearchNext => "next match",
        Command::SearchPrev => "prev match",
    }
}

/// Filter help rows by all whitespace-separated tokens (keys or description).
pub fn filter_rows(rows: &[HelpRow], query: &str) -> Vec<HelpRow> {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|term| term.to_lowercase())
        .collect();
    if terms.is_empty() {
        return rows.to_vec();
    }
    rows.iter()
        .filter(|row| {
            let haystack = format!("{} {}", row.keys, row.description).to_lowercase();
            terms.iter().all(|term| haystack.contains(term))
        })
        .cloned()
        .collect()
}

/// Markdown keymap reference for saving/sharing.
pub fn markdown(keymap: &Keymap) -> String {
    let mut out = String::from("# pgx keymap\n\n");
    for row in rows(keymap) {
        out.push_str(&format!("- **{}** — {}\n", row.keys, row.description));
    }
    out
}

/// Help overlay tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HelpTab {
    #[default]
    Keys,
    Commands,
    Schema,
    Cheat,
}

impl HelpTab {
    pub const ALL: [HelpTab; 4] = [
        HelpTab::Keys,
        HelpTab::Commands,
        HelpTab::Schema,
        HelpTab::Cheat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HelpTab::Keys => "Keys",
            HelpTab::Commands => "Commands",
            HelpTab::Schema => "Schema",
            HelpTab::Cheat => "Cheat",
        }
    }

    pub fn next(self) -> Self {
        match self {
            HelpTab::Keys => HelpTab::Commands,
            HelpTab::Commands => HelpTab::Schema,
            HelpTab::Schema => HelpTab::Cheat,
            HelpTab::Cheat => HelpTab::Keys,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            HelpTab::Keys => HelpTab::Cheat,
            HelpTab::Commands => HelpTab::Keys,
            HelpTab::Schema => HelpTab::Commands,
            HelpTab::Cheat => HelpTab::Schema,
        }
    }
}

/// Help rows for a specific tab.
pub fn rows_for_tab(keymap: &Keymap, tab: HelpTab) -> Vec<HelpRow> {
    match tab {
        HelpTab::Keys => rows(keymap),
        HelpTab::Commands => vec![
            row(":run [all]", "run selection / statement / whole buffer"),
            row(":cancel", "cancel the running query"),
            row(":connect <url>", "reconnect using a URL/keyword string"),
            row(
                ":export <fmt> [path]",
                "export active results (csv/tsv/json/md/sql)",
            ),
            row(
                ":open [path]",
                "load a SQL file; no path opens recent files",
            ),
            row(":write [path]", "write editor buffer to disk"),
            row(":runfile <path>", "open a SQL file and run it"),
            row(":recent", "reopen a recent SQL file"),
            row(":rename <name>", "rename the active editor tab"),
            row(":format", "format SQL in the active buffer"),
            row(
                ":replace <a> <b>",
                "literal replace all; :set regex on for regex",
            ),
            row(":snippet [add|del|list]", "manage snippets"),
            row(
                ":theme <name> | :themes",
                "switch theme or open live gallery",
            ),
            row(
                ":set <key> <value>",
                "toggle settings (regex, wrap, ws, casual...)",
            ),
            row(":plans", "browse saved EXPLAIN plans"),
            row(":lineage", "show tables/columns touched by current SQL"),
            row(
                ":commit-edits / :rollback-edits",
                "apply or discard staged cell edits",
            ),
            row(":help export [path]", "write this reference as Markdown"),
        ],
        HelpTab::Schema => vec![
            row("Alt-5 / Space d", "schema graph tab"),
            row("Space t", "focus schema tree"),
            row("t (graph)", "open selected table in tree"),
            row("c (graph)", "cycle focus: all / connected / schema"),
            row("v (graph)", "toggle layered / compact layout"),
            row("e (graph)", "toggle relation labels"),
            row("f (graph)", "fit graph to viewport"),
            row("/ (graph)", "filter tables"),
            row("; / ' (psql)", "\\dt, \\d name, \\dn, \\df, etc."),
            row("r", "refresh schema tree and graph"),
        ],
        HelpTab::Cheat => vec![
            row(
                "Alt-1..5",
                "Query / History / Connections / Settings / Schema",
            ),
            row("Ctrl-w h/j/k/l", "focus sidebar / results / editor"),
            row("Tab / Shift-Tab", "cycle pane focus"),
            row("Space", "which-key menu (Ctrl-Space while typing)"),
            row("Alt-Enter", "run selection or statement"),
            row("Ctrl-p", "command palette"),
            row("Ctrl-x", "completion popup"),
            row("Shift-←/→", "horizontal scroll editor"),
            row("h/l / ←/→", "move result columns (scrolls view)"),
            row("Enter", "inspect result cell"),
            row("y / Y", "copy cell / row"),
            row("Esc", "close overlay / back"),
        ],
    }
}

/// Complete Markdown reference (all help tabs).
pub fn markdown_all(keymap: &Keymap) -> String {
    let mut out = String::from("# pgx reference\n\n");
    for tab in HelpTab::ALL {
        out.push_str(&format!("## {}\n\n", tab.label()));
        for row in rows_for_tab(keymap, tab) {
            out.push_str(&format!("- **{}** — {}\n", row.keys, row.description));
        }
        out.push('\n');
    }
    out
}

/// Render help with tab strip and live search filter.
pub fn render_tab(
    frame: &mut Frame<'_>,
    area: Rect,
    rows: &[HelpRow],
    tab: HelpTab,
    filter: &str,
    searching: bool,
    theme: &Theme,
) {
    let visible = area.height.saturating_sub(2) as usize;
    let key_width = key_column_width(rows, area);
    let lines: Vec<Line> = rows
        .iter()
        .take(visible)
        .map(|row| {
            Line::from(vec![
                Span::styled(
                    format!(" {} ", pad_right(&row.keys, key_width)),
                    Style::new().fg(theme.accent_text()),
                ),
                Span::styled(row.description.clone(), Style::new().fg(theme.foreground())),
            ])
        })
        .collect();
    let tabs = HelpTab::ALL
        .iter()
        .map(|candidate| {
            if *candidate == tab {
                format!("[{}]", candidate.label())
            } else {
                candidate.label().to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let title = if searching {
        format!(" pgx help {tabs} · /{filter}▌ ")
    } else if !filter.is_empty() {
        format!(" pgx help {tabs} · /{filter} · {} matches ", rows.len())
    } else {
        format!(" pgx help {tabs} · Tab switch · / search ")
    };
    frame.render_widget(Clear, area);
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title(title)
            .style(Style::new().fg(theme.foreground()).bg(theme.background()))
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
}

#[cfg(test)]
mod tests {
    use super::rows;
    use crate::theme::Theme;
    use pgx_edit::keymap::Keymap;

    #[test]
    fn markdown_all_and_tabs_cover_all_sections() {
        use super::{HelpTab, markdown_all, render_tab, rows_for_tab};
        use crate::testing::render_to_string;
        let keymap = Keymap::normal();
        let commands = rows_for_tab(&keymap, HelpTab::Commands);
        assert!(commands.iter().any(|r| r.keys.contains(":runfile")));
        let markdown = markdown_all(&keymap);
        for tab in HelpTab::ALL {
            assert!(
                markdown.contains(&format!("## {}", tab.label())),
                "{markdown}"
            );
        }
        let rendered = render_to_string(80, 10, |frame| {
            render_tab(
                frame,
                frame.area(),
                &commands,
                HelpTab::Commands,
                "",
                false,
                &Theme::default(),
            );
        });
        assert!(rendered.contains("[Commands]"), "{rendered}");
        assert!(rendered.contains("Keys"), "{rendered}");
    }

    #[test]
    fn includes_app_and_keymap_rows() {
        let rows = rows(&Keymap::normal());
        assert!(rows.iter().any(|r| r.keys == "Space r"));
        assert!(rows.iter().any(|r| r.description == "undo"));
        let filtered = super::filter_rows(&rows, "pane maximize");
        assert!(
            filtered
                .iter()
                .any(|row| row.description.contains("maximize"))
        );
        assert!(super::filter_rows(&rows, "zzzz-no-match").is_empty());
        let markdown = super::markdown(&Keymap::normal());
        assert!(markdown.starts_with("# pgx keymap"));
        assert!(markdown.contains("**Space r**"));
        // Every keymap binding appears.
        assert!(rows.len() > Keymap::normal().all_bindings().len());
    }

    #[test]
    fn no_empty_descriptions() {
        for row in rows(&Keymap::normal()) {
            assert!(
                !row.description.is_empty(),
                "empty description for {}",
                row.keys
            );
            assert!(!row.keys.is_empty());
        }
    }

    #[test]
    fn render_aligns_wide_key_column() {
        use super::{HelpTab, render_tab};
        let rows = vec![
            super::HelpRow {
                keys: "中".into(),
                description: "desc1".into(),
            },
            super::HelpRow {
                keys: "ab".into(),
                description: "desc2".into(),
            },
        ];
        let backend = ratatui::backend::TestBackend::new(40, 4);
        let mut terminal = ratatui::Terminal::new(backend).expect("test backend");
        terminal
            .draw(|frame| {
                render_tab(
                    frame,
                    frame.area(),
                    &rows,
                    HelpTab::Keys,
                    "",
                    false,
                    &Theme::default(),
                );
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        // Inner starts at x=1; " {key:<16} " is 18 cells, so descriptions
        // start at x=19 for both ASCII and CJK keys.
        assert_eq!(buffer[(19, 1)].symbol(), "d");
        assert_eq!(buffer[(19, 2)].symbol(), "d");
    }
}
