use crate::theme::Theme;
use pgx_edit::{
    command::Command,
    keymap::{GlobalKeymap, Key, Keymap},
};
use ratatui::{
    Frame,
    layout::Rect,
    style::Style,
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};

pub fn render(frame: &mut Frame<'_>, area: Rect, prefix: &[Key], keymap: &Keymap, theme: &Theme) {
    let mut lines = Vec::new();
    for key in keymap.next_keys(prefix) {
        let mut sequence = prefix.to_vec();
        sequence.push(key);
        let label = keymap
            .lookup(&sequence)
            .map(command_label)
            .unwrap_or_else(|| "…".to_owned());
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {:3} ", key_label(key)),
                Style::new().fg(theme.accent_text()),
            ),
            Span::styled(label, Style::new().fg(theme.foreground())),
        ]));
    }

    let title = format!(
        "which-key{}",
        if prefix.is_empty() {
            String::new()
        } else {
            format!(": {}", key_sequence_label(prefix))
        }
    );
    frame.render_widget(Clear, area);
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .title(title)
            .style(Style::new().fg(theme.foreground()).bg(theme.background()))
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
}

/// Space menu from §4 of the master plan, rendered from the global keymap so
/// remapped bindings stay in sync with dispatch.
pub fn render_space(frame: &mut Frame<'_>, area: Rect, keymap: &GlobalKeymap, theme: &Theme) {
    const ORDER: &[(&str, &str)] = &[
        ("run-selection", "run selection"),
        ("run-buffer", "run buffer"),
        ("sql-editor", "query page (editor)"),
        ("sql-tree", "tables / tree"),
        ("toggle-tree", "toggle schema sidebar"),
        ("schema-map", "schema graph (tab)"),
        ("history", "history page"),
        ("snippets", "snippets picker"),
        ("tab-new", "new tab"),
        ("tab-close", "close tab"),
        ("tab-1", "switch tab (existing)"),
        ("export-csv", "export CSV (results)"),
        ("pager-open", "pager (results)"),
        ("connections", "connections page"),
        ("settings", "settings page"),
        ("toggle-expanded", "expanded (results)"),
        ("toggle-maximize", "maximize / restore pane"),
        ("help", "help"),
    ];
    let bindings = keymap.bindings();
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (action, label) in ORDER {
        let sequences: Vec<&Vec<Key>> = bindings
            .iter()
            .filter(|(id, _)| {
                id.strip_prefix("space.").is_some_and(|rest| {
                    rest == *action
                        || (*action == "tab-1"
                            && rest.strip_prefix("tab-").is_some_and(|digit| {
                                digit.len() == 1 && digit.parse::<u8>().is_ok()
                            }))
                })
            })
            .map(|(_, keys)| keys)
            .collect();
        if sequences.is_empty() {
            continue;
        }
        let keys = if *action == "tab-1" && sequences.len() > 1 {
            compact_tab_keys(&sequences)
        } else {
            key_sequence_label(sequences[0])
        };
        lines.push(Line::from(vec![
            Span::styled(format!(" {keys:3} "), Style::new().fg(theme.accent_text())),
            Span::styled((*label).to_owned(), Style::new().fg(theme.foreground())),
        ]));
    }
    frame.render_widget(Clear, area);
    let widget = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(theme.border_type())
            .title("space · Ctrl-Space while typing")
            .style(Style::new().fg(theme.foreground()).bg(theme.background()))
            .border_style(Style::new().fg(theme.accent())),
    );
    frame.render_widget(widget, area);
}

pub fn key_label(key: Key) -> String {
    match key {
        Key::Char(ch) => ch.to_string(),
        Key::Ctrl(ch) => format!("C-{ch}"),
        Key::CtrlBackspace => "C-bs".into(),
        Key::CtrlDelete => "C-del".into(),
        Key::Alt(ch) => format!("A-{ch}"),
        Key::Enter => "enter".into(),
        Key::Tab => "tab".into(),
        Key::Backspace => "bs".into(),
        Key::Delete => "del".into(),
        Key::Esc => "esc".into(),
        Key::Up => "up".into(),
        Key::Down => "down".into(),
        Key::Left => "left".into(),
        Key::Right => "right".into(),
        Key::Home => "home".into(),
        Key::End => "end".into(),
        Key::BackTab => "S-Tab".into(),
        Key::PageUp => "PgUp".into(),
        Key::PageDown => "PgDn".into(),
        Key::ShiftLeft => "S-Left".into(),
        Key::ShiftRight => "S-Right".into(),
        Key::CtrlEnter => "C-Enter".into(),
        Key::AltEnter => "A-Enter".into(),
        Key::F12 => "F12".into(),
    }
}

fn key_sequence_label(keys: &[Key]) -> String {
    keys.iter()
        .copied()
        .map(key_label)
        .collect::<Vec<_>>()
        .join(" ")
}

fn compact_tab_keys(sequences: &[&Vec<Key>]) -> String {
    let labels: Vec<String> = sequences
        .iter()
        .map(|keys| key_sequence_label(keys))
        .collect();
    if labels.len() == 2 {
        return format!("{}-{}", labels[0], labels[1]);
    }
    format!("{}-{}", labels[0], labels[labels.len() - 1])
}

fn command_label(command: Command) -> String {
    use pgx_edit::{command::AwaitChar, mode::Mode, motion::Motion, operator::Operator};
    match command {
        Command::Motion(motion) => match motion {
            Motion::Left => "left",
            Motion::Right => "right",
            Motion::Up => "up",
            Motion::Down => "down",
            Motion::WordForward => "next word",
            Motion::WordBackward => "prev word",
            Motion::WordEnd => "word end",
            Motion::LineStart => "line start",
            Motion::LineEnd => "line end",
            Motion::DocStart => "first line",
            Motion::DocEnd => "last line",
            Motion::Find(_) => "find char",
            Motion::Till(_) => "till char",
            Motion::FindBack(_) => "find back",
            Motion::TillBack(_) => "till back",
            Motion::SelectAll => "select all",
            Motion::SelectLine => "select line",
            Motion::Collapse => "collapse",
        }
        .to_owned(),
        Command::Operator(operator) => match operator {
            Operator::Delete => "delete",
            Operator::Change => "change",
            Operator::Yank => "yank",
            Operator::Paste => "paste",
            Operator::PasteBefore => "paste before",
            Operator::Indent => "indent",
            Operator::Outdent => "outdent",
            Operator::SwapCase => "swap case",
        }
        .to_owned(),
        Command::Mode(mode) => match mode {
            Mode::Normal => "normal",
            Mode::Insert => "insert",
            Mode::Select => "select",
        }
        .to_owned(),
        Command::InsertBefore => "insert before".into(),
        Command::InsertAfter => "insert after".into(),
        Command::InsertLineStart => "insert at line start".into(),
        Command::InsertLineEnd => "insert at line end".into(),
        Command::OpenBelow => "open line below".into(),
        Command::OpenAbove => "open line above".into(),
        Command::Undo => "undo".into(),
        Command::Redo => "redo".into(),
        Command::AwaitChar(kind) => match kind {
            AwaitChar::Find => "find",
            AwaitChar::Till => "till",
            AwaitChar::FindBack => "find back",
            AwaitChar::TillBack => "till back",
        }
        .to_owned(),
        Command::InsertText(_) => "insert".into(),
        Command::DeleteBackward => "delete back".into(),
        Command::DeleteForward => "delete fwd".into(),
        Command::DeleteWordBackward => "delete word back".into(),
        Command::DeleteWordForward => "delete word fwd".into(),
        Command::DeleteLine => "delete line".into(),
        Command::ClearEditor => "clear editor".into(),
        Command::SearchStart => "search".into(),
        Command::SearchNext => "next match".into(),
        Command::SearchPrev => "prev match".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{command_label, key_label};
    use pgx_edit::{command::Command, keymap::Key, motion::Motion};

    #[test]
    fn labels_keys_and_commands() {
        assert_eq!(key_label(Key::Char('g')), "g");
        assert_eq!(key_label(Key::Ctrl('w')), "C-w");
        assert_eq!(
            command_label(Command::Motion(Motion::WordForward)),
            "next word"
        );
    }
}
