use crate::action::{Action, AppState, Mode};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use pgx_edit::{command::Command, keymap::Key as EditKey};
use pgx_ui::layout::{LayoutRects, Pane, pane_at};

/// Translate one terminal event into zero or more reducer actions.
pub fn from_event(
    event: Event,
    state: &AppState,
    rects: &LayoutRects,
    size: (u16, u16),
) -> Vec<Action> {
    match event {
        Event::Key(key) if key.kind == KeyEventKind::Press => key_actions(key, state),
        Event::Mouse(mouse) => mouse_actions(mouse, state, rects, size),
        Event::Resize(_, _) => vec![Action::Redraw],
        Event::Paste(text) => vec![Action::EditorCommand(Command::InsertText(text))],
        _ => vec![Action::Tick],
    }
}

fn key_actions(key: KeyEvent, state: &AppState) -> Vec<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

    if ctrl && key.code == KeyCode::Char('w') {
        return vec![Action::PanePrefix];
    }

    if state.pane_prefix {
        let pane = match key.code {
            KeyCode::Char('h') => Pane::Tree,
            KeyCode::Char('j') => Pane::Results,
            KeyCode::Char('k') | KeyCode::Char('l') => Pane::Editor,
            _ => return vec![Action::Redraw],
        };
        return vec![Action::Focus(pane)];
    }

    if state.mode == Mode::Command {
        return match key.code {
            KeyCode::Enter => vec![Action::CommandSubmit],
            KeyCode::Esc => vec![Action::SetMode(Mode::Normal)],
            KeyCode::Backspace => vec![Action::CommandBackspace],
            KeyCode::Char(ch) => vec![Action::CommandInsert(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.grid_searching {
        return match key.code {
            KeyCode::Enter => vec![Action::GridSearchSubmit],
            KeyCode::Esc => vec![Action::GridCancel],
            KeyCode::Backspace => vec![Action::GridSearchBackspace],
            KeyCode::Char(ch) => vec![Action::GridSearchChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.tree_filtering {
        return match key.code {
            KeyCode::Enter => vec![Action::TreeFilterSubmit],
            KeyCode::Esc => vec![Action::TreeFilterCancel],
            KeyCode::Backspace => vec![Action::TreeFilterBackspace],
            KeyCode::Char(ch) => vec![Action::TreeFilterChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.focus == Pane::Results {
        if state.grid_prefix {
            return match key.code {
                KeyCode::Char('g') => vec![Action::GridPrefix, Action::GridGoto(false)],
                _ => vec![Action::GridPrefix],
            };
        }
        let grid_action = match key.code {
            KeyCode::Char('j') => Some(Action::GridMove { drow: 1, dcol: 0 }),
            KeyCode::Char('k') => Some(Action::GridMove { drow: -1, dcol: 0 }),
            KeyCode::Char('h') => Some(Action::GridMove { drow: 0, dcol: -1 }),
            KeyCode::Char('l') => Some(Action::GridMove { drow: 0, dcol: 1 }),
            KeyCode::Char('g') => Some(Action::GridPrefix),
            KeyCode::Char('G') => Some(Action::GridGoto(true)),
            KeyCode::Char('0') => Some(Action::GridColumn(false)),
            KeyCode::Char('$') => Some(Action::GridColumn(true)),
            KeyCode::Char('s') => Some(Action::GridSort),
            KeyCode::Char('x') => Some(Action::GridToggleExpanded),
            KeyCode::Char('f') => Some(Action::GridToggleFreeze),
            KeyCode::Char('y') => Some(Action::GridCopyCell),
            KeyCode::Char('Y') => Some(Action::GridCopyRow),
            KeyCode::Enter => Some(Action::GridInspect(true)),
            KeyCode::Char('/') => Some(Action::GridSearchStart),
            KeyCode::Esc => Some(Action::GridCancel),
            _ => None,
        };
        if let Some(action) = grid_action {
            return vec![action];
        }
    }

    if state.focus == Pane::Tree {
        if state.tree_prefix {
            return match key.code {
                KeyCode::Char('g') => vec![Action::TreeGoto { end: false }],
                _ => vec![Action::TreePrefix],
            };
        }
        let tree_action = match key.code {
            KeyCode::Char('j') => Some(Action::TreeMove { down: true }),
            KeyCode::Char('k') => Some(Action::TreeMove { down: false }),
            KeyCode::Char('g') => Some(Action::TreePrefix),
            KeyCode::Char('G') => Some(Action::TreeGoto { end: true }),
            KeyCode::Char('l') | KeyCode::Char('h') | KeyCode::Char('x') => {
                Some(Action::TreeToggle)
            }
            KeyCode::Enter => Some(Action::TreeDetail),
            KeyCode::Char('/') => Some(Action::TreeFilterStart),
            KeyCode::Char('r') => Some(Action::TreeRefresh),
            KeyCode::Char('s') => Some(Action::TreeInsertSelect),
            KeyCode::Char('d') => Some(Action::TreeDetail),
            KeyCode::Esc => Some(Action::TreeFilterCancel),
            _ => None,
        };
        if let Some(action) = tree_action {
            return vec![action];
        }
    }

    if key.code == KeyCode::Char(' ') {
        return vec![Action::SpacePrefix];
    }
    if state.space_prefix {
        return match key.code {
            KeyCode::Char('r') => vec![Action::SpacePrefix, Action::Run(false)],
            KeyCode::Char('R') => vec![Action::SpacePrefix, Action::Run(true)],
            KeyCode::Char('t') => vec![Action::SpacePrefix, Action::Focus(Pane::Tree)],
            _ => vec![Action::SpacePrefix],
        };
    }

    match key.code {
        KeyCode::F(12) => vec![Action::ForcePanic],
        KeyCode::Enter if state.connection_lost => vec![Action::Reconnect],
        KeyCode::Enter if ctrl || key.modifiers.contains(KeyModifiers::ALT) => {
            vec![Action::Run(false)]
        }
        KeyCode::Char('q') | KeyCode::Esc => vec![Action::Quit],
        KeyCode::Char('c') if ctrl => {
            if state.running {
                vec![Action::CancelQuery]
            } else {
                vec![Action::Quit]
            }
        }
        KeyCode::Char(':') => vec![Action::SetMode(Mode::Command), Action::CommandClear],
        _ => to_edit_key(key)
            .map(|mapped| vec![Action::EditorKey(mapped)])
            .unwrap_or_else(|| vec![Action::Tick]),
    }
}

fn to_edit_key(key: KeyEvent) -> Option<EditKey> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    Some(match key.code {
        KeyCode::Char(ch) if ctrl => EditKey::Ctrl(ch),
        KeyCode::Char(ch) if alt => EditKey::Alt(ch),
        KeyCode::Char(ch) => EditKey::Char(ch),
        KeyCode::Enter => EditKey::Enter,
        KeyCode::Tab => EditKey::Tab,
        KeyCode::Backspace => EditKey::Backspace,
        KeyCode::Esc => EditKey::Esc,
        KeyCode::Up => EditKey::Up,
        KeyCode::Down => EditKey::Down,
        KeyCode::Left => EditKey::Left,
        KeyCode::Right => EditKey::Right,
        KeyCode::Home => EditKey::Home,
        KeyCode::End => EditKey::End,
        _ => return None,
    })
}

fn mouse_actions(
    mouse: MouseEvent,
    state: &AppState,
    rects: &LayoutRects,
    size: (u16, u16),
) -> Vec<Action> {
    let border_x = rects.tree.x + rects.tree.width;
    let border_y = rects.editor.y + rects.editor.height;

    match mouse.kind {
        MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left) => {
            if mouse.column.abs_diff(border_x) <= 1 && mouse.row < rects.status.y {
                let width = f32::from(mouse.column) / f32::from(size.0.max(1));
                vec![Action::ResizeTree(width)]
            } else if mouse.row.abs_diff(border_y) <= 1
                && mouse.column > border_x
                && mouse.row < rects.status.y
            {
                let top = f32::from(rects.editor.y);
                let span =
                    f32::from(rects.results.y + rects.results.height) - f32::from(rects.editor.y);
                let height = (f32::from(mouse.row) - top) / span.max(1.0);
                vec![Action::ResizeEditor(height)]
            } else if in_rect(rects.editor, mouse.column, mouse.row) {
                let index = pgx_ui::editor::char_at_point(
                    &state.editor,
                    rects.editor,
                    mouse.column,
                    mouse.row,
                    state.editor.scroll,
                );
                vec![Action::EditorPointer {
                    index,
                    extend: mouse.kind == MouseEventKind::Drag(MouseButton::Left),
                }]
            } else if in_rect(rects.results, mouse.column, mouse.row) {
                if mouse.kind == MouseEventKind::Drag(MouseButton::Left)
                    && let Some(col) =
                        state
                            .grid
                            .border_at_point(rects.results, mouse.column, mouse.row)
                {
                    vec![Action::GridResize { col, delta: 1 }]
                } else if let Some((row, col)) =
                    state
                        .grid
                        .cell_at_point(rects.results, mouse.column, mouse.row)
                {
                    vec![Action::GridPointer { row, col }]
                } else {
                    vec![Action::Tick]
                }
            } else if in_rect(rects.tree, mouse.column, mouse.row)
                && mouse.kind == MouseEventKind::Down(MouseButton::Left)
            {
                let index = (mouse.row.saturating_sub(rects.tree.y + 1)) as usize + state.tree.top;
                vec![Action::Focus(Pane::Tree), Action::TreePointer { index }]
            } else if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                pane_at(rects, mouse.column, mouse.row)
                    .map(Action::Focus)
                    .into_iter()
                    .collect()
            } else {
                vec![Action::Tick]
            }
        }
        MouseEventKind::ScrollUp if in_rect(rects.editor, mouse.column, mouse.row) => {
            vec![Action::EditorScroll(-1)]
        }
        MouseEventKind::ScrollDown if in_rect(rects.editor, mouse.column, mouse.row) => {
            vec![Action::EditorScroll(1)]
        }
        MouseEventKind::ScrollUp if in_rect(rects.results, mouse.column, mouse.row) => {
            vec![Action::GridMove { drow: -1, dcol: 0 }]
        }
        MouseEventKind::ScrollDown if in_rect(rects.results, mouse.column, mouse.row) => {
            vec![Action::GridMove { drow: 1, dcol: 0 }]
        }
        MouseEventKind::ScrollUp if in_rect(rects.tree, mouse.column, mouse.row) => {
            vec![Action::TreeMove { down: false }]
        }
        MouseEventKind::ScrollDown if in_rect(rects.tree, mouse.column, mouse.row) => {
            vec![Action::TreeMove { down: true }]
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => vec![Action::Redraw],
        _ => vec![Action::Tick],
    }
}

fn in_rect(rect: ratatui::layout::Rect, x: u16, y: u16) -> bool {
    x >= rect.x && x < rect.x + rect.width && y >= rect.y && y < rect.y + rect.height
}

#[cfg(test)]
mod tests {
    use super::from_event;
    use crate::action::{Action, AppState, Mode};
    use crossterm::event::{
        Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEvent, MouseEventKind,
    };
    use pgx_ui::layout::{LayoutState, compute};
    use ratatui::layout::Rect;

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new_with_kind(
            code,
            modifiers,
            KeyEventKind::Press,
        ))
    }

    #[test]
    fn ctrl_w_then_j_focuses_results() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        assert!(matches!(
            from_event(
                key(KeyCode::Char('w'), KeyModifiers::CONTROL),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::PanePrefix
        ));
        state.reduce(Action::PanePrefix);
        let actions = from_event(
            key(KeyCode::Char('j'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::Focus(pgx_ui::layout::Pane::Results)
        ));
    }

    #[test]
    fn colon_enters_command_mode() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            key(KeyCode::Char(':'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::SetMode(Mode::Command)));
    }

    #[test]
    fn f12_forces_panic() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            key(KeyCode::F(12), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::ForcePanic));
    }

    #[test]
    fn tree_gg_goes_top_and_enter_opens_detail() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::Focus(pgx_ui::layout::Pane::Tree));
        let actions = from_event(
            key(KeyCode::Char('g'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::TreePrefix));
        state.reduce(Action::TreePrefix);
        let actions = from_event(
            key(KeyCode::Char('g'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::TreeGoto { end: false }));
        state.reduce(actions[0].clone());
        let actions = from_event(
            key(KeyCode::Enter, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::TreeDetail));
    }

    #[test]
    fn click_focuses_pane() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: 1,
                row: 1,
                modifiers: KeyModifiers::NONE,
            }),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::Focus(pgx_ui::layout::Pane::Tree)
        ));
    }
}
