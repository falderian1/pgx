use crate::command::{AwaitChar, Command};
use crate::mode::Mode;
use crate::motion::Motion;
use crate::operator::Operator;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Char(char),
    Ctrl(char),
    CtrlBackspace,
    CtrlDelete,
    Alt(char),
    Enter,
    Tab,
    Backspace,
    Delete,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
}

#[derive(Debug, Default, Clone)]
struct Node {
    command: Option<Command>,
    children: BTreeMap<Key, Node>,
}

/// Data-driven keymap. Every binding lives here, never in a match arm in the UI.
#[derive(Debug, Clone)]
pub struct Keymap {
    root: Node,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::normal()
    }
}

impl Keymap {
    pub fn normal() -> Self {
        let bindings: Vec<(Vec<Key>, Command)> = vec![
            (vec![Key::Char('h')], Command::Motion(Motion::Left)),
            (vec![Key::Char('j')], Command::Motion(Motion::Down)),
            (vec![Key::Char('k')], Command::Motion(Motion::Up)),
            (vec![Key::Char('l')], Command::Motion(Motion::Right)),
            (vec![Key::Left], Command::Motion(Motion::Left)),
            (vec![Key::Down], Command::Motion(Motion::Down)),
            (vec![Key::Up], Command::Motion(Motion::Up)),
            (vec![Key::Right], Command::Motion(Motion::Right)),
            (vec![Key::Char('w')], Command::Motion(Motion::WordForward)),
            (vec![Key::Char('b')], Command::Motion(Motion::WordBackward)),
            (vec![Key::Char('e')], Command::Motion(Motion::WordEnd)),
            (
                vec![Key::Char('g'), Key::Char('h')],
                Command::Motion(Motion::LineStart),
            ),
            (
                vec![Key::Char('g'), Key::Char('l')],
                Command::Motion(Motion::LineEnd),
            ),
            (
                vec![Key::Char('g'), Key::Char('g')],
                Command::Motion(Motion::DocStart),
            ),
            (
                vec![Key::Char('g'), Key::Char('e')],
                Command::Motion(Motion::DocEnd),
            ),
            (vec![Key::Char('f')], Command::AwaitChar(AwaitChar::Find)),
            (vec![Key::Char('t')], Command::AwaitChar(AwaitChar::Till)),
            (
                vec![Key::Char('F')],
                Command::AwaitChar(AwaitChar::FindBack),
            ),
            (
                vec![Key::Char('T')],
                Command::AwaitChar(AwaitChar::TillBack),
            ),
            (vec![Key::Char('%')], Command::Motion(Motion::SelectAll)),
            (vec![Key::Char('x')], Command::Motion(Motion::SelectLine)),
            (vec![Key::Char(';')], Command::Motion(Motion::Collapse)),
            (vec![Key::Char('v')], Command::Mode(Mode::Select)),
            (vec![Key::Char('i')], Command::InsertBefore),
            (vec![Key::Char('a')], Command::InsertAfter),
            (vec![Key::Char('I')], Command::InsertLineStart),
            (vec![Key::Char('A')], Command::InsertLineEnd),
            (vec![Key::Char('o')], Command::OpenBelow),
            (vec![Key::Char('O')], Command::OpenAbove),
            (vec![Key::Char('d')], Command::Operator(Operator::Delete)),
            (vec![Key::Char('c')], Command::Operator(Operator::Change)),
            (vec![Key::Char('y')], Command::Operator(Operator::Yank)),
            (vec![Key::Char('p')], Command::Operator(Operator::Paste)),
            (
                vec![Key::Char('P')],
                Command::Operator(Operator::PasteBefore),
            ),
            (vec![Key::Char('u')], Command::Undo),
            (vec![Key::Char('U')], Command::Redo),
            (vec![Key::Char('>')], Command::Operator(Operator::Indent)),
            (vec![Key::Char('<')], Command::Operator(Operator::Outdent)),
            (vec![Key::Char('~')], Command::Operator(Operator::SwapCase)),
            (vec![Key::Char('/')], Command::SearchStart),
            (vec![Key::Char('n')], Command::SearchNext),
            (vec![Key::Char('N')], Command::SearchPrev),
            (vec![Key::Delete], Command::DeleteForward),
            (vec![Key::CtrlBackspace], Command::DeleteWordBackward),
            (vec![Key::CtrlDelete], Command::DeleteWordForward),
            (vec![Key::Ctrl('k')], Command::DeleteLine),
            (vec![Key::Ctrl('l')], Command::ClearEditor),
            (vec![Key::Esc], Command::Mode(Mode::Normal)),
        ];

        let mut keymap = Self {
            root: Node::default(),
        };
        for (sequence, command) in bindings {
            keymap.insert(&sequence, command);
        }
        keymap
    }

    pub fn insert(&mut self, sequence: &[Key], command: Command) {
        let mut node = &mut self.root;
        for key in sequence {
            node = node.children.entry(*key).or_default();
        }
        node.command = Some(command);
    }

    /// Rebuild a keymap from the default bindings with user overrides.
    ///
    /// Each override maps a stable [`command_id`] to a new key sequence.
    pub fn with_overrides(overrides: &[(String, Vec<Key>)]) -> Self {
        let mut keymap = Self {
            root: Node::default(),
        };
        let mut seen = std::collections::HashSet::new();
        for (sequence, command) in Self::normal().all_bindings() {
            let id = command_id(&command);
            let replacement = overrides
                .iter()
                .rev()
                .find(|(name, _)| name == &id)
                .map(|(_, keys)| keys);
            if replacement.is_some() {
                if !seen.insert(id.clone()) {
                    continue;
                }
                if let Some(keys) = replacement
                    && !keys.is_empty()
                {
                    keymap.insert(keys, command);
                }
                continue;
            }
            keymap.insert(&sequence, command);
        }
        keymap
    }

    pub fn lookup(&self, sequence: &[Key]) -> Option<Command> {
        let node = self.traverse(sequence)?;
        node.command.clone()
    }

    /// True when `sequence` is a valid but incomplete prefix.
    pub fn is_prefix(&self, sequence: &[Key]) -> bool {
        match self.traverse(sequence) {
            Some(node) => !node.children.is_empty(),
            None => false,
        }
    }

    pub fn next_keys(&self, sequence: &[Key]) -> Vec<Key> {
        self.traverse(sequence)
            .map(|node| node.children.keys().copied().collect())
            .unwrap_or_default()
    }

    pub fn all_bindings(&self) -> Vec<(Vec<Key>, Command)> {
        let mut out = Vec::new();
        self.collect(&self.root, Vec::new(), &mut out);
        out
    }

    fn traverse(&self, sequence: &[Key]) -> Option<&Node> {
        let mut node = &self.root;
        for key in sequence {
            node = node.children.get(key)?;
        }
        Some(node)
    }

    fn collect(&self, node: &Node, prefix: Vec<Key>, out: &mut Vec<(Vec<Key>, Command)>) {
        if let Some(command) = &node.command {
            out.push((prefix.clone(), command.clone()));
        }
        for (key, child) in &node.children {
            let mut next = prefix.clone();
            next.push(*key);
            self.collect(child, next, out);
        }
    }
}

/// Stable identifier for a command, used by keymap overrides/config.
pub fn command_id(command: &Command) -> String {
    use crate::{command::AwaitChar, mode::Mode, motion::Motion, operator::Operator};
    match command {
        Command::Motion(motion) => match motion {
            Motion::Left => "motion-left".into(),
            Motion::Right => "motion-right".into(),
            Motion::Up => "motion-up".into(),
            Motion::Down => "motion-down".into(),
            Motion::WordForward => "motion-word-forward".into(),
            Motion::WordBackward => "motion-word-backward".into(),
            Motion::WordEnd => "motion-word-end".into(),
            Motion::LineStart => "motion-line-start".into(),
            Motion::LineEnd => "motion-line-end".into(),
            Motion::DocStart => "motion-doc-start".into(),
            Motion::DocEnd => "motion-doc-end".into(),
            Motion::Find(_) => "motion-find".into(),
            Motion::Till(_) => "motion-till".into(),
            Motion::FindBack(_) => "motion-find-back".into(),
            Motion::TillBack(_) => "motion-till-back".into(),
            Motion::SelectAll => "motion-select-all".into(),
            Motion::SelectLine => "motion-select-line".into(),
            Motion::Collapse => "motion-collapse".into(),
        },
        Command::Operator(operator) => match operator {
            Operator::Delete => "operator-delete".into(),
            Operator::Change => "operator-change".into(),
            Operator::Yank => "operator-yank".into(),
            Operator::Paste => "operator-paste".into(),
            Operator::PasteBefore => "operator-paste-before".into(),
            Operator::Indent => "operator-indent".into(),
            Operator::Outdent => "operator-outdent".into(),
            Operator::SwapCase => "operator-swap-case".into(),
        },
        Command::Mode(Mode::Normal) => "mode-normal".into(),
        Command::Mode(Mode::Insert) => "mode-insert".into(),
        Command::Mode(Mode::Select) => "mode-select".into(),
        Command::InsertBefore => "insert-before".into(),
        Command::InsertAfter => "insert-after".into(),
        Command::InsertLineStart => "insert-line-start".into(),
        Command::InsertLineEnd => "insert-line-end".into(),
        Command::OpenBelow => "open-below".into(),
        Command::OpenAbove => "open-above".into(),
        Command::Undo => "undo".into(),
        Command::Redo => "redo".into(),
        Command::AwaitChar(await_char) => match await_char {
            AwaitChar::Find => "await-find".into(),
            AwaitChar::Till => "await-till".into(),
            AwaitChar::FindBack => "await-find-back".into(),
            AwaitChar::TillBack => "await-till-back".into(),
        },
        Command::InsertText(_) => "insert-text".into(),
        Command::DeleteBackward => "delete-backward".into(),
        Command::DeleteForward => "delete-forward".into(),
        Command::DeleteWordBackward => "delete-word-backward".into(),
        Command::DeleteWordForward => "delete-word-forward".into(),
        Command::DeleteLine => "delete-line".into(),
        Command::ClearEditor => "clear-editor".into(),
        Command::SearchStart => "search-start".into(),
        Command::SearchNext => "search-next".into(),
        Command::SearchPrev => "search-prev".into(),
    }
}

/// Human-readable label for a key, used in help/editors.
pub fn key_label(key: &Key) -> String {
    match key {
        Key::Char(' ') => "Space".into(),
        Key::Char(ch) => ch.to_string(),
        Key::Ctrl(' ') => "Ctrl-Space".into(),
        Key::Ctrl(ch) => format!("Ctrl-{ch}"),
        Key::CtrlBackspace => "Ctrl-Backspace".into(),
        Key::CtrlDelete => "Ctrl-Delete".into(),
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
        Key::End => "End".into(),
    }
}

/// Serialize a key for `config.toml` overrides.
pub fn key_to_config(key: &Key) -> String {
    match key {
        Key::Char(ch) => format!("char:{ch}"),
        Key::Ctrl(ch) => format!("ctrl:{ch}"),
        Key::CtrlBackspace => "ctrl-backspace".into(),
        Key::CtrlDelete => "ctrl-delete".into(),
        Key::Alt(ch) => format!("alt:{ch}"),
        Key::Enter => "enter".into(),
        Key::Tab => "tab".into(),
        Key::Backspace => "backspace".into(),
        Key::Delete => "delete".into(),
        Key::Esc => "esc".into(),
        Key::Up => "up".into(),
        Key::Down => "down".into(),
        Key::Left => "left".into(),
        Key::Right => "right".into(),
        Key::Home => "home".into(),
        Key::End => "end".into(),
    }
}

/// Parse a serialized key token; returns `None` for unknown tokens.
pub fn key_from_config(token: &str) -> Option<Key> {
    let token = token.trim();
    if let Some(rest) = token.strip_prefix("char:") {
        return rest.chars().next().map(Key::Char);
    }
    if let Some(rest) = token.strip_prefix("ctrl:") {
        return rest.chars().next().map(Key::Ctrl);
    }
    if let Some(rest) = token.strip_prefix("alt:") {
        return rest.chars().next().map(Key::Alt);
    }
    Some(match token.to_ascii_lowercase().as_str() {
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "ctrl-backspace" => Key::CtrlBackspace,
        "ctrl-delete" => Key::CtrlDelete,
        "esc" | "escape" => Key::Esc,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{command::Command, motion::Motion};

    #[test]
    fn key_config_roundtrip() {
        for key in [
            Key::Char('w'),
            Key::Ctrl('r'),
            Key::CtrlBackspace,
            Key::CtrlDelete,
            Key::Alt('x'),
            Key::Enter,
            Key::Esc,
            Key::Left,
        ] {
            let token = key_to_config(&key);
            assert_eq!(key_from_config(&token), Some(key));
        }
        assert_eq!(key_from_config("nope"), None);
    }

    #[test]
    fn overrides_replace_command_binding_and_drop_conflicts() {
        let id = command_id(&Command::Motion(Motion::WordForward));
        let keymap = Keymap::with_overrides(&[(id, vec![Key::Char('W')])]);
        assert!(!matches!(
            keymap.lookup(&[Key::Char('w')]),
            Some(Command::Motion(Motion::WordForward))
        ));
        assert!(matches!(
            keymap.lookup(&[Key::Char('W')]),
            Some(Command::Motion(Motion::WordForward))
        ));
    }

    #[test]
    fn resolves_single_and_multi_key_bindings() {
        let keymap = Keymap::normal();
        assert!(matches!(
            keymap.lookup(&[Key::Char('w')]),
            Some(Command::Motion(Motion::WordForward))
        ));
        assert!(matches!(
            keymap.lookup(&[Key::Char('g'), Key::Char('g')]),
            Some(Command::Motion(Motion::DocStart))
        ));
    }

    #[test]
    fn reports_prefixes_for_which_key() {
        let keymap = Keymap::normal();
        assert!(keymap.is_prefix(&[Key::Char('g')]));
        assert!(!keymap.is_prefix(&[Key::Char('g'), Key::Char('g')]));
        assert!(
            keymap
                .next_keys(&[Key::Char('g')])
                .contains(&Key::Char('g'))
        );
    }

    #[test]
    fn every_bound_key_is_data() {
        assert!(Keymap::normal().all_bindings().len() >= 30);
    }
}
