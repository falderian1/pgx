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
    EditorCommand(Command),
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
    pub pane_prefix: bool,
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
            pane_prefix: false,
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
            Action::Redraw | Action::Tick => self.dirty = true,
            Action::ForcePanic => self.dirty = true,
            Action::Quit => self.quit = true,
        }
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
