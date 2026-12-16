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
        row("Tab / Shift-Tab", "next / previous pane"),
        row("Space t", "schema tree"),
        row("Space h", "history page"),
        row("Space s", "snippets picker"),
        row("Space e", "export CSV"),
        row("Space p", "pager"),
        row("Space c", "connections page"),
        row("Space ,", "settings page"),
        row("Alt-1..4", "switch page"),
        row(
            "Enter/n/e/d (conn.)",
            "connect / new / edit / delete connection",
        ),
        row("[ / ] (results)", "results / output panel"),
        row("Space x", "toggle expanded"),
        row("Space n", "new tab"),
        row("Space w", "close tab"),
        row("Space 1-9", "switch to an existing tab"),
        row("Ctrl-x", "completion"),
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

/// Render the help screen.
pub fn render(frame: &mut Frame<'_>, area: Rect, rows: &[HelpRow], theme: &Theme) {
    let visible = area.height.saturating_sub(2) as usize;
    let lines: Vec<Line> = rows
        .iter()
        .take(visible)
        .map(|row| {
            Line::from(vec![
                Span::styled(
                    format!(" {:<16} ", row.keys),
                    Style::new().fg(theme.accent()),
                ),
                Span::styled(row.description.clone(), Style::new().fg(theme.foreground())),
            ])
        })
        .collect();
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title("pgx help")
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
}

#[cfg(test)]
mod tests {
    use super::rows;
    use pgx_edit::keymap::Keymap;

    #[test]
    fn includes_app_and_keymap_rows() {
        let rows = rows(&Keymap::normal());
        assert!(rows.iter().any(|r| r.keys == "Space r"));
        assert!(rows.iter().any(|r| r.description == "undo"));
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
}
