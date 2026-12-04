use pgx_db::{exec::DbEvent, result::ResultSet, splitter};
use pgx_edit::{
    command::{self, AwaitChar, Command},
    editor::EditorState,
    keymap::{Key, Keymap},
    mode::Mode as EditorMode,
    motion::Motion,
};
use pgx_ui::layout::{LayoutState, Pane};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "normal",
            Mode::Command => "command",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunRequest {
    pub sql: String,
    pub start: usize,
}

#[derive(Debug, Clone)]
pub enum Action {
    Focus(Pane),
    PanePrefix,
    SetMode(Mode),
    CommandInsert(char),
    CommandBackspace,
    CommandClear,
    CommandSubmit,
    ResizeTree(f32),
    ResizeEditor(f32),
    EditorKey(Key),
    EditorScroll(i16),
    EditorPointer { index: usize, extend: bool },
    EditorCommand(Command),
    SpacePrefix,
    Run(bool),
    CancelQuery,
    Reconnect,
    DbEvent(DbEvent),
    Redraw,
    Tick,
    ForcePanic,
    Quit,
}

#[derive(Debug)]
pub struct AppState {
    pub focus: Pane,
    pub mode: Mode,
    pub command: String,
    pub layout: LayoutState,
    pub editor: EditorState,
    pub keymap: Keymap,
    pub key_prefix: Vec<Key>,
    pub await_char: Option<AwaitChar>,
    pub pane_prefix: bool,
    pub space_prefix: bool,
    pub connected: bool,
    pub connection_lost: bool,
    pub connection_label: String,
    pub running: bool,
    pub txn: String,
    pub status_message: String,
    pub results: Vec<ResultSet>,
    pub error_caret: Option<usize>,
    pub pending_run: Option<RunRequest>,
    pub pending_connect: Option<String>,
    pub dirty: bool,
    pub quit: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            focus: Pane::Editor,
            mode: Mode::Normal,
            command: String::new(),
            layout: LayoutState::default(),
            editor: EditorState::new("-- pgx\nselect 1;\n"),
            keymap: Keymap::normal(),
            key_prefix: Vec::new(),
            await_char: None,
            pane_prefix: false,
            space_prefix: false,
            connected: false,
            connection_lost: false,
            connection_label: "not connected".into(),
            running: false,
            txn: "idle".into(),
            status_message: "ready".into(),
            results: Vec::new(),
            error_caret: None,
            pending_run: None,
            pending_connect: None,
            dirty: true,
            quit: false,
        }
    }
}

impl AppState {
    /// Pure reducer: every input becomes an Action, UI state is mutated here only.
    pub fn reduce(&mut self, action: Action) {
        match action {
            Action::Focus(pane) => {
                self.focus = pane;
                self.pane_prefix = false;
                self.dirty = true;
            }
            Action::PanePrefix => {
                self.pane_prefix = !self.pane_prefix;
                self.dirty = true;
            }
            Action::SetMode(mode) => {
                self.mode = mode;
                self.dirty = true;
            }
            Action::CommandInsert(ch) => {
                if self.mode == Mode::Command {
                    self.command.push(ch);
                    self.dirty = true;
                }
            }
            Action::CommandBackspace => {
                if self.mode == Mode::Command {
                    self.command.pop();
                    self.dirty = true;
                }
            }
            Action::CommandClear => {
                if self.mode == Mode::Command {
                    self.command.clear();
                    self.dirty = true;
                }
            }
            Action::CommandSubmit => {
                if self.mode == Mode::Command {
                    let command = self.command.trim().to_owned();
                    self.command.clear();
                    self.mode = Mode::Normal;
                    if command == "q" || command == "quit" {
                        self.quit = true;
                    } else if let Some(url) = command.strip_prefix("connect ") {
                        self.pending_connect = Some(url.trim().to_owned());
                        self.status_message = "connecting".into();
                    }
                    self.dirty = true;
                }
            }
            Action::ResizeTree(width) => {
                self.layout.tree_width = width.clamp(0.12, 0.45);
                self.dirty = true;
            }
            Action::ResizeEditor(height) => {
                self.layout.editor_height = height.clamp(0.20, 0.70);
                self.dirty = true;
            }
            Action::SpacePrefix => {
                self.space_prefix = !self.space_prefix;
                self.dirty = true;
            }
            Action::Run(whole) => {
                if self.connected && !self.running {
                    self.pending_run = Some(self.run_request(whole));
                    self.running = true;
                    self.status_message = "running".into();
                    self.dirty = true;
                }
            }
            Action::CancelQuery => {
                if self.running {
                    self.status_message = "cancelling".into();
                    self.dirty = true;
                } else {
                    self.quit = true;
                }
            }
            Action::Reconnect => {
                self.connection_lost = false;
                self.status_message = "reconnecting".into();
                self.dirty = true;
            }
            Action::DbEvent(event) => self.apply_db_event(event),
            Action::EditorKey(key) => self.editor_key(key),
            Action::EditorScroll(delta) => {
                let scroll = (self.editor.scroll as i32 + delta as i32).max(0) as usize;
                self.editor.scroll = scroll.min(self.editor.buffer.line_count());
                self.dirty = true;
            }
            Action::EditorPointer { index, extend } => {
                let selection = if extend {
                    self.editor.selection.with_head(index)
                } else {
                    pgx_edit::selection::Selection::point(index)
                };
                self.editor.set_selection(selection);
                self.editor.set_mode(EditorMode::Normal);
                self.dirty = true;
            }
            Action::EditorCommand(command) => {
                command::apply(&mut self.editor, command);
                self.dirty = true;
            }
            Action::Redraw | Action::Tick => self.dirty = true,
            Action::ForcePanic => self.dirty = true,
            Action::Quit => self.quit = true,
        }
    }

    fn run_request(&self, whole: bool) -> RunRequest {
        let text = self.editor.buffer.text();
        if whole {
            return RunRequest {
                sql: text,
                start: 0,
            };
        }
        let (start, end) = self.editor.selection.range();
        if start < end {
            return RunRequest {
                sql: self.editor.buffer.slice(start, end),
                start,
            };
        }

        let head = self.editor.selection.head();
        let statement = splitter::split(&text)
            .into_iter()
            .find(|statement| {
                head >= statement.start && head < statement.start + statement.sql.chars().count()
            })
            .or_else(|| splitter::split(&text).into_iter().last());
        match statement {
            Some(statement) => RunRequest {
                sql: statement.sql,
                start: statement.start,
            },
            None => RunRequest {
                sql: text,
                start: 0,
            },
        }
    }

    fn apply_db_event(&mut self, event: DbEvent) {
        match event {
            DbEvent::Connected(label) => {
                self.connected = true;
                self.connection_lost = false;
                self.connection_label = label;
                self.status_message = "connected".into();
            }
            DbEvent::Results { sets, elapsed, txn } => {
                self.results = sets;
                self.error_caret = None;
                self.txn = txn;
                self.status_message = format!("{} ms", elapsed.as_millis());
            }
            DbEvent::Error {
                message,
                position,
                buffer_start,
            } => {
                self.error_caret = position.map(|offset| buffer_start + offset);
                self.status_message = format!("query failed: {message}");
                self.txn = "failed".into();
            }
            DbEvent::Cancelled => {
                self.status_message = "cancelled".into();
            }
            DbEvent::Disconnected => {
                self.connected = false;
                self.connection_lost = true;
                self.status_message = "connection lost — Enter to reconnect".into();
            }
        }
        self.running = false;
        self.dirty = true;
    }

    fn editor_key(&mut self, key: Key) {
        if self.editor.mode == EditorMode::Insert {
            match key {
                Key::Char(ch) => {
                    command::apply(&mut self.editor, Command::InsertText(ch.to_string()));
                }
                Key::Tab => {
                    command::apply(&mut self.editor, Command::InsertText("  ".into()));
                }
                Key::Enter => {
                    command::apply(&mut self.editor, Command::InsertText("\n".into()));
                }
                Key::Backspace => {
                    command::apply(&mut self.editor, Command::DeleteBackward);
                }
                Key::Esc => self.editor.set_mode(EditorMode::Normal),
                _ => {}
            }
            self.dirty = true;
            return;
        }

        if let Some(kind) = self.await_char.take() {
            if let Key::Char(ch) = key {
                let motion = match kind {
                    AwaitChar::Find => Motion::Find(ch),
                    AwaitChar::Till => Motion::Till(ch),
                    AwaitChar::FindBack => Motion::FindBack(ch),
                    AwaitChar::TillBack => Motion::TillBack(ch),
                };
                command::apply(&mut self.editor, Command::Motion(motion));
            }
            self.dirty = true;
            return;
        }

        self.key_prefix.push(key);
        if let Some(command) = self.keymap.lookup(&self.key_prefix) {
            self.key_prefix.clear();
            if let Command::AwaitChar(kind) = command {
                self.await_char = Some(kind);
            } else {
                command::apply(&mut self.editor, command);
            }
        } else if !self.keymap.is_prefix(&self.key_prefix) {
            self.key_prefix.clear();
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, AppState, Mode};
    use pgx_ui::layout::Pane;

    #[test]
    fn focus_switches_and_clears_prefix() {
        let mut state = AppState::default();
        state.reduce(Action::PanePrefix);
        state.reduce(Action::Focus(Pane::Tree));
        assert_eq!(state.focus, Pane::Tree);
        assert!(!state.pane_prefix);
    }

    #[test]
    fn command_q_quits_and_resets_mode() {
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "q".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert!(state.quit);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.command.is_empty());
    }

    #[test]
    fn resize_is_clamped() {
        let mut state = AppState::default();
        state.reduce(Action::ResizeTree(5.0));
        state.reduce(Action::ResizeEditor(-1.0));
        assert_eq!(state.layout.tree_width, 0.45);
        assert_eq!(state.layout.editor_height, 0.20);
    }
}
