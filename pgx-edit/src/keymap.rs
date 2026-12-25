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
    BackTab,
    PageUp,
    PageDown,
    ShiftLeft,
    ShiftRight,
    CtrlEnter,
    AltEnter,
    F12,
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

/// Scoped keymap for app-level, non-editor actions.
///
/// Defaults live in [`GlobalKeymap::default_bindings`]; every keybinding is
/// data, remappable by stable `scope.action` ids through [`GlobalKeymap::new`].
#[derive(Debug, Default, Clone)]
struct GlobalNode {
    action: Option<&'static str>,
    children: BTreeMap<Key, GlobalNode>,
}

#[derive(Debug, Clone)]
pub struct GlobalKeymap {
    scopes: BTreeMap<String, GlobalNode>,
}

impl Default for GlobalKeymap {
    fn default() -> Self {
        Self::new(&[])
    }
}

impl GlobalKeymap {
    pub fn new(overrides: &[(String, Vec<Key>)]) -> Self {
        let mut keymap = Self {
            scopes: BTreeMap::new(),
        };
        for (scope, sequence, action) in Self::default_bindings() {
            let id = format!("{scope}.{action}");
            let replacement = overrides
                .iter()
                .rev()
                .find(|(name, _)| name == &id)
                .map(|(_, keys)| keys);
            let keys = match replacement {
                Some(keys) if keys.is_empty() => continue,
                Some(keys) => keys.as_slice(),
                None => sequence.as_slice(),
            };
            let root = keymap.scopes.entry(scope.to_owned()).or_default();
            let mut node = root;
            for key in keys {
                node = node.children.entry(*key).or_default();
            }
            node.action = Some(action);
        }
        keymap
    }

    pub fn lookup(&self, scope: &str, sequence: &[Key]) -> Option<&'static str> {
        self.traverse(scope, sequence).and_then(|node| node.action)
    }

    pub fn is_prefix(&self, scope: &str, sequence: &[Key]) -> bool {
        self.traverse(scope, sequence)
            .is_some_and(|node| !node.children.is_empty())
    }

    pub fn next_keys(&self, scope: &str, sequence: &[Key]) -> Vec<Key> {
        self.traverse(scope, sequence)
            .map(|node| node.children.keys().copied().collect())
            .unwrap_or_default()
    }

    pub fn bindings(&self) -> Vec<(String, Vec<Key>)> {
        let mut out = Vec::new();
        for (scope, root) in &self.scopes {
            self.collect(scope, root, Vec::new(), &mut out);
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn traverse(&self, scope: &str, sequence: &[Key]) -> Option<&GlobalNode> {
        let mut node = self.scopes.get(scope)?;
        for key in sequence {
            node = node.children.get(key)?;
        }
        Some(node)
    }

    fn collect(
        &self,
        scope: &str,
        node: &GlobalNode,
        prefix: Vec<Key>,
        out: &mut Vec<(String, Vec<Key>)>,
    ) {
        if let Some(action) = node.action {
            out.push((format!("{scope}.{action}"), prefix.clone()));
        }
        for (key, child) in &node.children {
            let mut next = prefix.clone();
            next.push(*key);
            self.collect(scope, child, next, out);
        }
    }

    fn default_bindings() -> Vec<(&'static str, Vec<Key>, &'static str)> {
        let mut b: Vec<(&'static str, Vec<Key>, &'static str)> = vec![
            ("global", vec![Key::Ctrl('p')], "picker-commands"),
            ("global", vec![Key::Ctrl('w')], "pane-prefix"),
            ("global", vec![Key::Char(' ')], "space-prefix"),
            ("global", vec![Key::Ctrl(' ')], "space-prefix"),
            ("global", vec![Key::Tab], "focus-next"),
            ("global", vec![Key::BackTab], "focus-prev"),
            ("global", vec![Key::ShiftLeft], "scroll-left"),
            ("global", vec![Key::ShiftRight], "scroll-right"),
            ("global", vec![Key::F12], "force-panic"),
            ("global", vec![Key::Enter], "enter"),
            ("global", vec![Key::CtrlEnter], "run"),
            ("global", vec![Key::AltEnter], "run"),
            ("global", vec![Key::Char('?')], "help"),
            ("global", vec![Key::Char('q')], "quit"),
            ("global", vec![Key::Ctrl('c')], "cancel"),
            ("global", vec![Key::Char(':')], "command-mode"),
            ("pane", vec![Key::Char('z')], "toggle-maximize"),
            ("pane", vec![Key::Char('t')], "toggle-tree"),
            ("pane", vec![Key::Char('<')], "shrink-sidebar"),
            ("pane", vec![Key::Char('>')], "grow-sidebar"),
            ("pane", vec![Key::Char('-')], "shrink-editor"),
            ("pane", vec![Key::Char('+')], "grow-editor"),
            ("pane", vec![Key::Char('h')], "tree"),
            ("pane", vec![Key::Char('j')], "results"),
            ("pane", vec![Key::Char('k')], "editor"),
            ("pane", vec![Key::Char('l')], "editor"),
            ("space", vec![Key::Char('r')], "run-selection"),
            ("space", vec![Key::Char('R')], "run-buffer"),
            ("space", vec![Key::Char('q')], "sql-editor"),
            ("space", vec![Key::Char('t')], "sql-tree"),
            ("space", vec![Key::Char('b')], "toggle-tree"),
            ("space", vec![Key::Char('h')], "history"),
            ("space", vec![Key::Char('d')], "schema-map"),
            ("space", vec![Key::Char('s')], "snippets"),
            ("space", vec![Key::Char('n')], "tab-new"),
            ("space", vec![Key::Char('w')], "tab-close"),
            ("space", vec![Key::Char('e')], "export-csv"),
            ("space", vec![Key::Char('c')], "connections"),
            ("space", vec![Key::Char(',')], "settings"),
            ("space", vec![Key::Char('x')], "toggle-expanded"),
            ("space", vec![Key::Char('z')], "toggle-maximize"),
            ("space", vec![Key::Char('?')], "help"),
            ("space", vec![Key::Char('p')], "pager-open"),
            ("grid", vec![Key::Char('j')], "move-down"),
            ("grid", vec![Key::Down], "move-down"),
            ("grid", vec![Key::Char('k')], "move-up"),
            ("grid", vec![Key::Up], "move-up"),
            ("grid", vec![Key::Char('h')], "move-left"),
            ("grid", vec![Key::Left], "move-left"),
            ("grid", vec![Key::Char('l')], "move-right"),
            ("grid", vec![Key::Right], "move-right"),
            ("grid", vec![Key::Char('g')], "prefix"),
            ("grid", vec![Key::Char('G')], "goto-bottom"),
            ("grid", vec![Key::PageUp], "page-up"),
            ("grid", vec![Key::PageDown], "page-down"),
            ("grid", vec![Key::Char('0')], "col-start"),
            ("grid", vec![Key::Char('H')], "col-start"),
            ("grid", vec![Key::Char('$')], "col-end"),
            ("grid", vec![Key::Char('L')], "col-end"),
            ("grid", vec![Key::Char('s')], "sort"),
            ("grid", vec![Key::Char('n')], "next-match"),
            ("grid", vec![Key::Char('N')], "prev-match"),
            ("grid", vec![Key::Char('x')], "toggle-expanded"),
            ("grid", vec![Key::Char('f')], "freeze"),
            ("grid", vec![Key::Char('F')], "filter-only"),
            ("grid", vec![Key::Char('r')], "row-numbers"),
            ("grid", vec![Key::Char('y')], "copy-cell"),
            ("grid", vec![Key::Char('Y')], "copy-row"),
            ("grid", vec![Key::Char('v')], "range-select"),
            ("grid", vec![Key::Char('I')], "insert-row"),
            ("grid", vec![Key::Char('O')], "duplicate-row"),
            ("grid", vec![Key::Char('e')], "edit-cell"),
            ("grid", vec![Key::Char('D')], "delete-row"),
            ("grid", vec![Key::Char('c')], "columns-picker"),
            ("grid", vec![Key::Char('p')], "pin-result"),
            ("grid", vec![Key::Char('z')], "collapse"),
            ("grid", vec![Key::Char('E')], "export-csv"),
            ("grid", vec![Key::Char('S')], "sort-reset"),
            ("grid", vec![Key::Char('P')], "pager-open"),
            ("grid", vec![Key::Char('[')], "result-prev"),
            ("grid", vec![Key::Char(']')], "result-next"),
            ("grid", vec![Key::Enter], "inspect"),
            ("grid", vec![Key::Char('/')], "search-start"),
            ("grid", vec![Key::Esc], "cancel"),
            ("tree", vec![Key::Char('j')], "move-down"),
            ("tree", vec![Key::Down], "move-down"),
            ("tree", vec![Key::Char('k')], "move-up"),
            ("tree", vec![Key::Up], "move-up"),
            ("tree", vec![Key::Left], "left"),
            ("tree", vec![Key::Right], "right"),
            ("tree", vec![Key::Char('g')], "prefix"),
            ("tree", vec![Key::Char('G')], "goto-bottom"),
            ("tree", vec![Key::Char('l')], "toggle"),
            ("tree", vec![Key::Char('h')], "toggle"),
            ("tree", vec![Key::Char('x')], "toggle"),
            ("tree", vec![Key::Enter], "detail"),
            ("tree", vec![Key::Char('d')], "detail"),
            ("tree", vec![Key::Char('/')], "filter-start"),
            ("tree", vec![Key::Char('r')], "refresh"),
            ("tree", vec![Key::Char('s')], "insert-select"),
            ("history", vec![Key::Char('j')], "move-down"),
            ("history", vec![Key::Down], "move-down"),
            ("history", vec![Key::Char('k')], "move-up"),
            ("history", vec![Key::Up], "move-up"),
            ("history", vec![Key::Char('g')], "select-first"),
            ("history", vec![Key::Char('G')], "select-last"),
            ("history", vec![Key::Enter], "open"),
            ("history", vec![Key::Char('y')], "copy"),
            ("history", vec![Key::Char('p')], "toggle-pin"),
            ("history", vec![Key::Char('a')], "toggle-scope"),
            ("history", vec![Key::Char('/')], "filter-start"),
            ("history", vec![Key::Esc], "back"),
            ("connections", vec![Key::Char('j')], "move-down"),
            ("connections", vec![Key::Down], "move-down"),
            ("connections", vec![Key::Char('k')], "move-up"),
            ("connections", vec![Key::Up], "move-up"),
            ("connections", vec![Key::Char('g')], "select-first"),
            ("connections", vec![Key::Char('G')], "select-last"),
            ("connections", vec![Key::Enter], "connect"),
            ("connections", vec![Key::Char('r')], "reconnect"),
            ("connections", vec![Key::Char('n')], "new"),
            ("connections", vec![Key::Char('e')], "edit"),
            ("connections", vec![Key::Char('d')], "delete"),
            ("connections", vec![Key::Char('D')], "duplicate"),
            ("connections", vec![Key::Char('R')], "rename"),
            ("connections", vec![Key::Char('t')], "test"),
            ("connections", vec![Key::Char('y')], "copy-handle"),
            ("connections", vec![Key::Esc], "back"),
            ("settings", vec![Key::Char('j')], "move-down"),
            ("settings", vec![Key::Down], "move-down"),
            ("settings", vec![Key::Char('k')], "move-up"),
            ("settings", vec![Key::Up], "move-up"),
            ("settings", vec![Key::Char('h')], "adjust-left"),
            ("settings", vec![Key::Char('l')], "adjust-right"),
            ("settings", vec![Key::Enter], "toggle"),
            ("settings", vec![Key::Esc], "back"),
            ("schema-map", vec![Key::Esc], "close"),
            ("schema-map", vec![Key::Char('d')], "close"),
            ("schema-map", vec![Key::Char('c')], "cycle-focus"),
            ("schema-map", vec![Key::Ctrl('c')], "close"),
            ("schema-map", vec![Key::Char('h')], "pan-left"),
            ("schema-map", vec![Key::Left], "pan-left"),
            ("schema-map", vec![Key::Char('l')], "pan-right"),
            ("schema-map", vec![Key::Right], "pan-right"),
            ("schema-map", vec![Key::Char('j')], "pan-down"),
            ("schema-map", vec![Key::Down], "pan-down"),
            ("schema-map", vec![Key::Char('k')], "pan-up"),
            ("schema-map", vec![Key::Up], "pan-up"),
            ("schema-map", vec![Key::Tab], "step-next"),
            ("schema-map", vec![Key::Char(']')], "step-next"),
            ("schema-map", vec![Key::BackTab], "step-prev"),
            ("schema-map", vec![Key::Char('[')], "step-prev"),
            ("schema-map", vec![Key::Char('g')], "edge-prev"),
            ("schema-map", vec![Key::Char('G')], "edge-next"),
            ("schema-map", vec![Key::Char('+')], "zoom-in"),
            ("schema-map", vec![Key::Char('=')], "zoom-in"),
            ("schema-map", vec![Key::Char('-')], "zoom-out"),
            ("schema-map", vec![Key::Char('_')], "zoom-out"),
            ("schema-map", vec![Key::Char('0')], "reset"),
            ("schema-map", vec![Key::Char('f')], "fit"),
            ("schema-map", vec![Key::Char('e')], "edge-labels"),
            ("schema-map", vec![Key::Char('v')], "toggle-layout"),
            ("schema-map", vec![Key::Char('t')], "open-tree"),
            ("schema-map", vec![Key::Enter], "query"),
            ("schema-map", vec![Key::Char('/')], "filter-start"),
            ("schema-map", vec![Key::Char('r')], "refresh"),
            ("output", vec![Key::Char('/')], "filter-start"),
            ("output", vec![Key::Char('c')], "clear"),
            ("output", vec![Key::Esc], "cancel"),
            ("output", vec![Key::Char('[')], "panel-prev"),
            ("output", vec![Key::Char(']')], "panel-next"),
            ("output", vec![Key::Tab], "panel-next"),
            ("output", vec![Key::BackTab], "panel-prev"),
            ("help", vec![Key::Esc], "close"),
            ("help", vec![Key::Char('?')], "close"),
            ("help", vec![Key::Char('q')], "close"),
            ("help", vec![Key::Ctrl('c')], "close"),
            ("help", vec![Key::Tab], "tab-next"),
            ("help", vec![Key::BackTab], "tab-prev"),
            ("help", vec![Key::Char('1')], "tab-1"),
            ("help", vec![Key::Char('2')], "tab-2"),
            ("help", vec![Key::Char('3')], "tab-3"),
            ("help", vec![Key::Char('4')], "tab-4"),
            ("help", vec![Key::Char('/')], "search-start"),
            ("help", vec![Key::Char('j')], "scroll-down"),
            ("help", vec![Key::Char('k')], "scroll-up"),
            ("help", vec![Key::Char('d')], "page-down"),
            ("help", vec![Key::Char('u')], "page-up"),
            ("help", vec![Key::PageDown], "page-down"),
            ("help", vec![Key::PageUp], "page-up"),
            ("help", vec![Key::Char('g')], "top"),
            ("help", vec![Key::Char('G')], "bottom"),
            ("pager", vec![Key::Esc], "close"),
            ("pager", vec![Key::Char('q')], "close"),
            ("pager", vec![Key::Ctrl('c')], "close"),
            ("pager", vec![Key::Char('j')], "scroll-down"),
            ("pager", vec![Key::Down], "scroll-down"),
            ("pager", vec![Key::Char('k')], "scroll-up"),
            ("pager", vec![Key::Up], "scroll-up"),
            ("pager", vec![Key::Char('d')], "page-down"),
            ("pager", vec![Key::PageDown], "page-down"),
            ("pager", vec![Key::Char('u')], "page-up"),
            ("pager", vec![Key::PageUp], "page-up"),
            ("pager", vec![Key::Char('g')], "top"),
            ("pager", vec![Key::Char('G')], "bottom"),
            ("pager", vec![Key::Char('w')], "wrap"),
            ("pager", vec![Key::Char('r')], "toggle-regex"),
            ("pager", vec![Key::Char('a')], "toggle-case"),
            ("pager", vec![Key::Char('/')], "search-start"),
            ("pager", vec![Key::Char('n')], "next-match"),
            ("pager", vec![Key::Char('N')], "prev-match"),
            ("picker", vec![Key::Esc], "cancel"),
            ("picker", vec![Key::Ctrl('c')], "cancel"),
            ("picker", vec![Key::Enter], "accept"),
            ("picker", vec![Key::Tab], "accept"),
            ("picker", vec![Key::Backspace], "backspace"),
            ("picker", vec![Key::Down], "move-down"),
            ("picker", vec![Key::Ctrl('n')], "move-down"),
            ("picker", vec![Key::Up], "move-up"),
            ("picker", vec![Key::Ctrl('p')], "move-up"),
            ("copy", vec![Key::Ctrl('c')], "cancel"),
            ("connecting", vec![Key::Esc], "cancel"),
            ("command", vec![Key::Enter], "submit"),
            ("command", vec![Key::Esc], "cancel"),
            ("command", vec![Key::Ctrl('c')], "cancel"),
            ("command", vec![Key::Backspace], "backspace"),
            ("command", vec![Key::Tab], "next-field"),
            ("command", vec![Key::Down], "next-field"),
            ("command", vec![Key::BackTab], "prev-field"),
            ("command", vec![Key::Up], "prev-field"),
            ("grid-search", vec![Key::Enter], "submit"),
            ("grid-search", vec![Key::Esc], "cancel"),
            ("grid-search", vec![Key::Ctrl('c')], "cancel"),
            ("grid-search", vec![Key::Backspace], "backspace"),
            ("notifications-filter", vec![Key::Enter], "submit"),
            ("notifications-filter", vec![Key::Esc], "cancel"),
            ("notifications-filter", vec![Key::Ctrl('c')], "cancel"),
            ("notifications-filter", vec![Key::Backspace], "backspace"),
            ("tree-filter", vec![Key::Enter], "submit"),
            ("tree-filter", vec![Key::Esc], "cancel"),
            ("tree-filter", vec![Key::Ctrl('c')], "cancel"),
            ("tree-filter", vec![Key::Backspace], "backspace"),
            ("history-filter", vec![Key::Enter], "submit"),
            ("history-filter", vec![Key::Esc], "cancel"),
            ("history-filter", vec![Key::Ctrl('c')], "cancel"),
            ("history-filter", vec![Key::Backspace], "backspace"),
            ("schema-map-filter", vec![Key::Enter], "submit"),
            ("schema-map-filter", vec![Key::Esc], "cancel"),
            ("schema-map-filter", vec![Key::Ctrl('c')], "cancel"),
            ("schema-map-filter", vec![Key::Backspace], "backspace"),
            ("conn-form", vec![Key::Enter], "stop"),
            ("conn-form", vec![Key::Esc], "stop"),
            ("conn-form", vec![Key::Ctrl('c')], "stop"),
            ("conn-form", vec![Key::Backspace], "backspace"),
            ("conn-form-nav", vec![Key::Char('j')], "move-down"),
            ("conn-form-nav", vec![Key::Down], "move-down"),
            ("conn-form-nav", vec![Key::Tab], "move-down"),
            ("conn-form-nav", vec![Key::Char('k')], "move-up"),
            ("conn-form-nav", vec![Key::Up], "move-up"),
            ("conn-form-nav", vec![Key::BackTab], "move-up"),
            ("conn-form-nav", vec![Key::Char('i')], "start-typing"),
            ("conn-form-nav", vec![Key::Enter], "enter"),
            ("conn-form-nav", vec![Key::Esc], "cancel"),
            ("editor-search", vec![Key::Enter], "enter"),
            ("editor-search", vec![Key::Esc], "cancel"),
            ("editor-search", vec![Key::Ctrl('c')], "cancel"),
            ("editor-search", vec![Key::Ctrl('r')], "redo-search"),
            ("editor-search", vec![Key::Tab], "tab"),
            ("editor-search", vec![Key::Backspace], "backspace"),
            ("help-search", vec![Key::Enter], "submit"),
            ("help-search", vec![Key::Esc], "cancel"),
            ("help-search", vec![Key::Ctrl('c')], "cancel"),
            ("help-search", vec![Key::Backspace], "backspace"),
            ("pager-search", vec![Key::Enter], "submit"),
            ("pager-search", vec![Key::Esc], "cancel"),
            ("pager-search", vec![Key::Ctrl('c')], "cancel"),
            ("pager-search", vec![Key::Ctrl('r')], "toggle-regex"),
            ("pager-search", vec![Key::Alt('r')], "toggle-regex"),
            ("pager-search", vec![Key::Ctrl('a')], "toggle-case"),
            ("pager-search", vec![Key::Alt('a')], "toggle-case"),
            ("pager-search", vec![Key::Backspace], "backspace"),
            ("confirm", vec![Key::Char('y')], "accept"),
            ("confirm", vec![Key::Char('Y')], "accept"),
            ("confirm", vec![Key::Enter], "accept"),
            ("confirm", vec![Key::Char('n')], "cancel"),
            ("confirm", vec![Key::Char('N')], "cancel"),
            ("confirm", vec![Key::Esc], "cancel"),
            ("confirm", vec![Key::Ctrl('c')], "cancel"),
            ("context-menu", vec![Key::Esc], "close"),
            ("context-menu", vec![Key::Char('q')], "close"),
            ("context-menu", vec![Key::Enter], "accept"),
            ("context-menu", vec![Key::Char('j')], "move-down"),
            ("context-menu", vec![Key::Down], "move-down"),
            ("context-menu", vec![Key::Char('k')], "move-up"),
            ("context-menu", vec![Key::Up], "move-up"),
            ("global", vec![Key::Alt('1')], "page-1"),
            ("global", vec![Key::Alt('2')], "page-2"),
            ("global", vec![Key::Alt('3')], "page-3"),
            ("global", vec![Key::Alt('4')], "page-4"),
            ("global", vec![Key::Alt('5')], "page-5"),
            ("keymap-editor", vec![Key::Esc], "cancel"),
            ("keymap-editor", vec![Key::Ctrl('c')], "cancel"),
            ("keymap-editor", vec![Key::Char('j')], "move-down"),
            ("keymap-editor", vec![Key::Down], "move-down"),
            ("keymap-editor", vec![Key::Char('k')], "move-up"),
            ("keymap-editor", vec![Key::Up], "move-up"),
            ("keymap-editor", vec![Key::Enter], "capture-start"),
            ("keymap-editor", vec![Key::Char('x')], "clear"),
            ("keymap-editor", vec![Key::Delete], "clear"),
            ("keymap-editor", vec![Key::Char('r')], "reset"),
            ("snippet-manager", vec![Key::Esc], "cancel"),
            ("snippet-manager", vec![Key::Ctrl('c')], "cancel"),
            ("snippet-manager", vec![Key::Char('j')], "move-down"),
            ("snippet-manager", vec![Key::Down], "move-down"),
            ("snippet-manager", vec![Key::Char('k')], "move-up"),
            ("snippet-manager", vec![Key::Up], "move-up"),
            ("snippet-manager", vec![Key::Char('n')], "new"),
            ("snippet-manager", vec![Key::Char('e')], "edit"),
            ("snippet-manager", vec![Key::Enter], "edit"),
            ("snippet-manager", vec![Key::Char('d')], "delete"),
            ("snippet-manager", vec![Key::Delete], "delete"),
            ("snippet-edit", vec![Key::Tab], "field-next"),
            ("snippet-edit", vec![Key::Down], "field-next"),
            ("snippet-edit", vec![Key::BackTab], "field-prev"),
            ("snippet-edit", vec![Key::Up], "field-prev"),
            ("snippet-edit", vec![Key::Backspace], "backspace"),
            ("snippet-edit", vec![Key::Enter], "save"),
            ("snippet-edit", vec![Key::Esc], "cancel"),
            ("snippet-edit", vec![Key::Ctrl('c')], "cancel"),
            ("macro-manager", vec![Key::Esc], "cancel"),
            ("macro-manager", vec![Key::Ctrl('c')], "cancel"),
            ("macro-manager", vec![Key::Char('j')], "move-down"),
            ("macro-manager", vec![Key::Down], "move-down"),
            ("macro-manager", vec![Key::Char('k')], "move-up"),
            ("macro-manager", vec![Key::Up], "move-up"),
            ("macro-manager", vec![Key::Char('r')], "record-toggle"),
            ("macro-manager", vec![Key::Enter], "play"),
            ("macro-manager", vec![Key::Char('d')], "delete"),
            ("macro-manager", vec![Key::Delete], "delete"),
            ("export-dialog", vec![Key::Tab], "field-next"),
            ("export-dialog", vec![Key::Down], "down"),
            ("export-dialog", vec![Key::BackTab], "field-prev"),
            ("export-dialog", vec![Key::Up], "up"),
            ("export-dialog", vec![Key::Left], "value-prev"),
            ("export-dialog", vec![Key::Right], "value-next"),
            ("export-dialog", vec![Key::Enter], "submit"),
            ("export-dialog", vec![Key::Ctrl('c')], "cancel"),
            ("export-dialog", vec![Key::Esc], "cancel"),
            ("export-dialog", vec![Key::Backspace], "backspace"),
            ("copy-wizard", vec![Key::Tab], "field-next"),
            ("copy-wizard", vec![Key::Down], "field-next"),
            ("copy-wizard", vec![Key::BackTab], "field-prev"),
            ("copy-wizard", vec![Key::Up], "field-prev"),
            ("copy-wizard", vec![Key::Left], "left"),
            ("copy-wizard", vec![Key::Right], "right"),
            ("copy-wizard", vec![Key::Enter], "submit"),
            ("copy-wizard", vec![Key::Ctrl('c')], "cancel"),
            ("copy-wizard", vec![Key::Esc], "cancel"),
            ("copy-wizard", vec![Key::Backspace], "backspace"),
        ];
        b.extend([
            ("grid", vec![Key::Char('g'), Key::Char('g')], "goto-top"),
            ("tree", vec![Key::Char('g'), Key::Char('g')], "goto-top"),
            ("space", vec![Key::Char('1')], "tab-1"),
            ("space", vec![Key::Char('2')], "tab-2"),
            ("space", vec![Key::Char('3')], "tab-3"),
            ("space", vec![Key::Char('4')], "tab-4"),
            ("space", vec![Key::Char('5')], "tab-5"),
            ("space", vec![Key::Char('6')], "tab-6"),
            ("space", vec![Key::Char('7')], "tab-7"),
            ("space", vec![Key::Char('8')], "tab-8"),
            ("space", vec![Key::Char('9')], "tab-9"),
        ]);
        b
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
        Key::BackTab => "BackTab".into(),
        Key::PageUp => "PageUp".into(),
        Key::PageDown => "PageDown".into(),
        Key::ShiftLeft => "Shift-Left".into(),
        Key::ShiftRight => "Shift-Right".into(),
        Key::CtrlEnter => "Ctrl-Enter".into(),
        Key::AltEnter => "Alt-Enter".into(),
        Key::F12 => "F12".into(),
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
        Key::BackTab => "backtab".into(),
        Key::PageUp => "pageup".into(),
        Key::PageDown => "pagedown".into(),
        Key::ShiftLeft => "shift-left".into(),
        Key::ShiftRight => "shift-right".into(),
        Key::CtrlEnter => "ctrl-enter".into(),
        Key::AltEnter => "alt-enter".into(),
        Key::F12 => "f12".into(),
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
        "backtab" => Key::BackTab,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "shift-left" => Key::ShiftLeft,
        "shift-right" => Key::ShiftRight,
        "ctrl-enter" => Key::CtrlEnter,
        "alt-enter" => Key::AltEnter,
        "f12" => Key::F12,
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

    #[test]
    fn global_keymap_overrides_scope_binding() {
        let keymap = GlobalKeymap::new(&[("global.quit".into(), vec![Key::Ctrl('q')])]);
        assert_eq!(keymap.lookup("global", &[Key::Char('q')]), None);
        assert_eq!(keymap.lookup("global", &[Key::Ctrl('q')]), Some("quit"));
        assert_eq!(
            keymap.lookup("space", &[Key::Char('r')]),
            Some("run-selection")
        );
    }

    #[test]
    fn global_keymap_has_modal_scopes() {
        let keymap = GlobalKeymap::default();
        assert_eq!(keymap.lookup("export-dialog", &[Key::Esc]), Some("cancel"));
        assert_eq!(
            keymap.lookup("keymap-editor", &[Key::Enter]),
            Some("capture-start")
        );
        assert_eq!(
            keymap.lookup("snippet-edit", &[Key::Tab]),
            Some("field-next")
        );
    }
}
