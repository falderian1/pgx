use crate::command::{AwaitChar, Command};
use crate::mode::Mode;
use crate::motion::Motion;
use crate::operator::Operator;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    Char(char),
    Ctrl(char),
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

#[cfg(test)]
mod tests {
    use super::{Key, Keymap};
    use crate::{command::Command, motion::Motion};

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
