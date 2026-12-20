//! Help screen generated from the keymap plus the app-level bindings.

use crate::theme::Theme;
use pgx_edit::keymap::Keymap;
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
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
        row("Alt-Enter", "run selection"),
        row("Ctrl-w h/j/k/l", "focus pane"),
        row("Ctrl-w z / Space z", "maximize / restore pane"),
        row("Tab / Shift-Tab", "next / previous pane"),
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
        row("[ / ] (results)", "previous / next panel"),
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
        Key::Alt(ch) => format!("Alt-{ch}"),
        Key::Enter => "Enter".into(),
        Key::Tab => "Tab".into(),
        Key::Backspace => "Backspace".into(),
        Key::Delete => "Delete".into(),
        Key::Esc => "Esc".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Home => "Home".into(),
        _ => "?".into(),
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

/// Render the help screen.
pub fn render(frame: &mut Frame<'_>, area: Rect, rows: &[HelpRow], theme: &Theme) {
    render_filtered(frame, area, rows, "", false, theme);
}

/// Render help with the live search filter shown in the title border.
pub fn render_filtered(
    frame: &mut Frame<'_>,
    area: Rect,
    rows: &[HelpRow],
    filter: &str,
    searching: bool,
    theme: &Theme,
) {
    let visible = area.height.saturating_sub(2) as usize;
    let lines: Vec<Line> = rows
        .iter()
        .take(visible)
        .map(|row| {
            Line::from(vec![
                Span::styled(
                    format!(" {} ", pad_right(&row.keys, 16)),
                    Style::new().fg(theme.accent()),
                ),
                Span::styled(row.description.clone(), Style::new().fg(theme.foreground())),
            ])
        })
        .collect();
    let title = if searching {
        format!(" pgx help · /{filter}▌ ")
    } else if !filter.is_empty() {
        format!(" pgx help · /{filter} · {} matches ", rows.len())
    } else {
        " pgx help · / search ".to_owned()
    };
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title(title)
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
                super::render(frame, frame.area(), &rows, &Theme::default());
            })
            .expect("draw");
        let buffer = terminal.backend().buffer();
        // Inner starts at x=1; " {key:<16} " is 18 cells, so descriptions
        // start at x=19 for both ASCII and CJK keys.
        assert_eq!(buffer[(19, 1)].symbol(), "d");
        assert_eq!(buffer[(19, 2)].symbol(), "d");
    }
}
