use crate::action::{Action, AppState, Mode};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use pgx_edit::{command::Command, keymap::Key as EditKey};
use pgx_ui::layout::{LayoutRects, Pane, pane_at};
use pgx_ui::pages::{Page, page_at, panel_tab_at};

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
        Event::Paste(text) => paste_actions(text, state),
        _ => vec![Action::Tick],
    }
}

fn paste_actions(text: String, state: &AppState) -> Vec<Action> {
    let plain = |text: &str| {
        text.chars()
            .filter(|ch| !matches!(ch, '\r' | '\n'))
            .collect::<Vec<_>>()
    };
    if state.mode == Mode::Command {
        return plain(&text)
            .into_iter()
            .map(Action::CommandInsert)
            .collect();
    }
    if state.grid_searching {
        return plain(&text)
            .into_iter()
            .map(Action::GridSearchChar)
            .collect();
    }
    if state.notifications_filtering {
        return plain(&text)
            .into_iter()
            .map(Action::NotificationsFilterChar)
            .collect();
    }
    if state.tree_filtering {
        return plain(&text)
            .into_iter()
            .map(Action::TreeFilterChar)
            .collect();
    }
    if state.history_filtering {
        return plain(&text)
            .into_iter()
            .map(Action::HistoryFilterChar)
            .collect();
    }
    if state.editor_searching {
        return plain(&text)
            .into_iter()
            .map(|ch| Action::EditorKey(EditKey::Char(ch)))
            .collect();
    }
    if state.page == Page::Connections && state.conn_form.as_ref().is_some_and(|form| form.typing) {
        return vec![Action::ConnFormText(text)];
    }
    if state.help_open || state.context.open || state.page == Page::Schema {
        return vec![];
    }
    if state.pager.open {
        if state.pager.searching {
            return plain(&text)
                .into_iter()
                .map(Action::PagerSearchChar)
                .collect();
        }
        return vec![];
    }
    if state.picker.open {
        return plain(&text).into_iter().map(Action::PickerChar).collect();
    }
    if state.page == Page::Sql && state.focus == Pane::Editor {
        return vec![Action::EditorCommand(Command::InsertText(text))];
    }
    vec![]
}

fn key_actions(key: KeyEvent, state: &AppState) -> Vec<Action> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // Captured text inputs and modal overlays own their keys before any
    // pane/page shortcut (Ctrl-w, Alt-1..5, grid/tree/editor keymaps).
    if state.mode == Mode::Command {
        return match key.code {
            KeyCode::Enter => vec![Action::CommandSubmit],
            KeyCode::Esc => vec![Action::SetMode(Mode::Normal)],
            KeyCode::Char('c') if ctrl => vec![Action::SetMode(Mode::Normal)],
            KeyCode::Backspace => vec![Action::CommandBackspace],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::CommandInsert(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.grid_searching {
        return match key.code {
            KeyCode::Enter => vec![Action::GridSearchSubmit],
            KeyCode::Esc => vec![Action::GridCancel],
            KeyCode::Char('c') if ctrl => vec![Action::GridCancel],
            KeyCode::Backspace => vec![Action::GridSearchBackspace],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::GridSearchChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.notifications_filtering {
        return match key.code {
            KeyCode::Enter => vec![Action::NotificationsFilterSubmit],
            KeyCode::Esc => vec![Action::NotificationsFilterCancel],
            KeyCode::Char('c') if ctrl => vec![Action::NotificationsFilterCancel],
            KeyCode::Backspace => vec![Action::NotificationsFilterBackspace],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::NotificationsFilterChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.tree_filtering {
        return match key.code {
            KeyCode::Enter => vec![Action::TreeFilterSubmit],
            KeyCode::Esc => vec![Action::TreeFilterCancel],
            KeyCode::Char('c') if ctrl => vec![Action::TreeFilterCancel],
            KeyCode::Backspace => vec![Action::TreeFilterBackspace],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::TreeFilterChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.history_filtering {
        return match key.code {
            KeyCode::Enter => vec![Action::HistoryFilterSubmit],
            KeyCode::Esc => vec![Action::HistoryFilterCancel],
            KeyCode::Char('c') if ctrl => vec![Action::HistoryFilterCancel],
            KeyCode::Backspace => vec![Action::HistoryFilterBackspace],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::HistoryFilterChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.page == Page::Connections && state.conn_form.as_ref().is_some_and(|form| form.typing) {
        return match key.code {
            KeyCode::Enter | KeyCode::Esc => vec![Action::ConnFormStopTyping],
            KeyCode::Char('c') if ctrl => vec![Action::ConnFormStopTyping],
            KeyCode::Backspace => vec![Action::ConnFormBackspace],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::ConnFormChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.editor_searching {
        return match key.code {
            KeyCode::Enter => vec![Action::EditorKey(EditKey::Enter)],
            KeyCode::Esc => vec![Action::EditorKey(EditKey::Esc)],
            KeyCode::Char('c') if ctrl => vec![Action::EditorKey(EditKey::Esc)],
            KeyCode::Char('r') if ctrl => vec![Action::EditorKey(EditKey::Ctrl('r'))],
            KeyCode::Tab => vec![Action::EditorKey(EditKey::Tab)],
            KeyCode::Backspace => vec![Action::EditorKey(EditKey::Backspace)],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::EditorKey(EditKey::Char(ch))],
            _ => vec![],
        };
    }

    if state.context.open {
        return match key.code {
            KeyCode::Esc | KeyCode::Char('q') => vec![Action::ContextClose],
            KeyCode::Enter => vec![Action::ContextAccept],
            KeyCode::Char('j') | KeyCode::Down => vec![Action::ContextMove(true)],
            KeyCode::Char('k') | KeyCode::Up => vec![Action::ContextMove(false)],
            _ => vec![Action::ContextClose],
        };
    }

    if state.page == Page::Schema && !state.space_prefix {
        if state.schema_map.filtering {
            return match key.code {
                KeyCode::Enter => vec![Action::SchemaMapFilterSubmit],
                KeyCode::Esc => vec![Action::SchemaMapFilterCancel],
                KeyCode::Char('c') if ctrl => vec![Action::SchemaMapFilterCancel],
                KeyCode::Backspace => vec![Action::SchemaMapFilterBackspace],
                KeyCode::Char(ch) if !ctrl && !alt => vec![Action::SchemaMapFilterChar(ch)],
                _ => vec![],
            };
        }
        let action = match key.code {
            KeyCode::Esc | KeyCode::Char('d') if !ctrl && !alt => Some(Action::SchemaMapClose),
            KeyCode::Char('h') | KeyCode::Left if !ctrl && !alt => {
                Some(Action::SchemaMapPan { dx: -4, dy: 0 })
            }
            KeyCode::Char('l') | KeyCode::Right if !ctrl && !alt => {
                Some(Action::SchemaMapPan { dx: 4, dy: 0 })
            }
            KeyCode::Char('k') | KeyCode::Up if !ctrl && !alt => {
                Some(Action::SchemaMapPan { dx: 0, dy: -1 })
            }
            KeyCode::Char('j') | KeyCode::Down if !ctrl && !alt => {
                Some(Action::SchemaMapPan { dx: 0, dy: 1 })
            }
            KeyCode::Tab | KeyCode::Char(']') if !ctrl && !alt => Some(Action::SchemaMapStep(1)),
            KeyCode::BackTab | KeyCode::Char('[') if !ctrl && !alt => {
                Some(Action::SchemaMapStep(-1))
            }
            KeyCode::Char('g') if !ctrl && !alt => Some(Action::SchemaMapSelectEdge(false)),
            KeyCode::Char('G') if !ctrl && !alt => Some(Action::SchemaMapSelectEdge(true)),
            KeyCode::Char('+') | KeyCode::Char('=') if !ctrl && !alt => {
                Some(Action::SchemaMapZoom(1))
            }
            KeyCode::Char('-') | KeyCode::Char('_') if !ctrl && !alt => {
                Some(Action::SchemaMapZoom(-1))
            }
            KeyCode::Char('0') if !ctrl && !alt => Some(Action::SchemaMapReset),
            KeyCode::Char('f') if !ctrl && !alt => Some(Action::SchemaMapFit),
            KeyCode::Char('c') if !ctrl && !alt => Some(Action::SchemaMapCycleFocus),
            KeyCode::Char('e') if !ctrl && !alt => Some(Action::SchemaMapToggleEdgeLabels),
            KeyCode::Char('v') if !ctrl && !alt => Some(Action::SchemaMapToggleLayout),
            KeyCode::Char('t') if !ctrl && !alt => Some(Action::SchemaMapOpenInTree),
            KeyCode::Enter => Some(Action::SchemaMapQuery),
            KeyCode::Char('/') if !ctrl && !alt => Some(Action::SchemaMapFilterStart),
            KeyCode::Char('r') if !ctrl && !alt => Some(Action::TreeRefresh),
            _ => None,
        };
        if let Some(action) = action {
            return vec![action];
        }
    }

    if state.help_open {
        let page = state.term_size.1.saturating_sub(2).max(1) as isize;
        if state.help_searching {
            return match key.code {
                KeyCode::Enter => vec![Action::HelpSearchSubmit],
                KeyCode::Esc => vec![Action::HelpSearchCancel],
                KeyCode::Char('c') if ctrl => vec![Action::HelpSearchCancel],
                KeyCode::Backspace => vec![Action::HelpSearchBackspace],
                KeyCode::Char(ch) if !ctrl && !alt => vec![Action::HelpSearchChar(ch)],
                _ => vec![],
            };
        }
        return match key.code {
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => vec![Action::HelpClose],
            KeyCode::Tab => vec![Action::HelpNextTab(false)],
            KeyCode::BackTab => vec![Action::HelpNextTab(true)],
            KeyCode::Char(ch @ '1'..='4') => {
                let index = ch as usize - '1' as usize;
                vec![Action::HelpTab(pgx_ui::help::HelpTab::ALL[index])]
            }
            KeyCode::Char('/') => vec![Action::HelpSearchStart],
            KeyCode::Char('j') | KeyCode::Down if !ctrl && !alt => {
                vec![Action::HelpScroll(1)]
            }
            KeyCode::Char('k') | KeyCode::Up if !ctrl && !alt => {
                vec![Action::HelpScroll(-1)]
            }
            KeyCode::Char('d') if !ctrl && !alt => {
                vec![Action::HelpScroll((page / 2).max(1))]
            }
            KeyCode::Char('u') if !ctrl && !alt => {
                vec![Action::HelpScroll(-(page / 2).max(1))]
            }
            KeyCode::PageDown if !ctrl && !alt => vec![Action::HelpScroll(page)],
            KeyCode::PageUp if !ctrl && !alt => vec![Action::HelpScroll(-page)],
            KeyCode::Char('g') if !ctrl && !alt => vec![Action::HelpGoto(false)],
            KeyCode::Char('G') if !ctrl && !alt => vec![Action::HelpGoto(true)],
            _ => vec![],
        };
    }

    if state.pager.open {
        if state.pager.searching {
            return match key.code {
                KeyCode::Enter => vec![Action::PagerSearchSubmit],
                KeyCode::Esc => vec![Action::PagerSearchCancel],
                KeyCode::Char('c') if ctrl => vec![Action::PagerSearchCancel],
                KeyCode::Backspace => vec![Action::PagerSearchBackspace],
                KeyCode::Char(ch) if !ctrl && !alt => vec![Action::PagerSearchChar(ch)],
                _ => vec![],
            };
        }
        return match key.code {
            KeyCode::Esc | KeyCode::Char('q') if !ctrl => vec![Action::PagerClose],
            KeyCode::Char('j') | KeyCode::Down if !alt => vec![Action::PagerScroll(1)],
            KeyCode::Char('k') | KeyCode::Up if !alt => vec![Action::PagerScroll(-1)],
            KeyCode::Char('d') if !ctrl && !alt => vec![Action::PagerScroll(10)],
            KeyCode::Char('u') if !ctrl && !alt => vec![Action::PagerScroll(-10)],
            KeyCode::Char('g') if !ctrl && !alt => vec![Action::PagerGoto(false)],
            KeyCode::Char('G') if !ctrl && !alt => vec![Action::PagerGoto(true)],
            KeyCode::Char('w') if !ctrl && !alt => vec![Action::PagerWrap],
            KeyCode::Char('/') if !ctrl && !alt => vec![Action::PagerSearchStart],
            KeyCode::Char('n') if !ctrl && !alt => vec![Action::PagerNextMatch(true)],
            KeyCode::Char('N') if !ctrl && !alt => vec![Action::PagerNextMatch(false)],
            _ => vec![],
        };
    }

    if state.picker.open {
        return match key.code {
            KeyCode::Esc => vec![Action::PickerCancel],
            KeyCode::Char('c') if ctrl => vec![Action::PickerCancel],
            KeyCode::Enter | KeyCode::Tab => vec![Action::PickerAccept],
            KeyCode::Backspace => vec![Action::PickerBackspace],
            KeyCode::Down => vec![Action::PickerMove(true)],
            KeyCode::Up => vec![Action::PickerMove(false)],
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::PickerChar(ch)],
            _ => vec![],
        };
    }

    if ctrl && key.code == KeyCode::Char('p') {
        return vec![Action::PickerOpenCommands];
    }

    if ctrl && key.code == KeyCode::Char('w') {
        return vec![Action::PanePrefix];
    }

    if state.pane_prefix {
        if key.code == KeyCode::Char('z') {
            return vec![Action::PanePrefix, Action::ToggleMaximize];
        }
        let pane = match key.code {
            KeyCode::Char('h') => Pane::Tree,
            KeyCode::Char('j') => Pane::Results,
            KeyCode::Char('k') | KeyCode::Char('l') => Pane::Editor,
            _ => return vec![Action::PanePrefix, Action::Redraw],
        };
        return vec![Action::Focus(pane)];
    }

    // Alt-1..5 switch top-level pages (editor tabs stay on Space 1-9).
    if alt && let KeyCode::Char(ch @ '1'..='5') = key.code {
        let page = Page::ALL[(ch as usize) - ('1' as usize)];
        return vec![Action::PageSwitch(page)];
    }

    // Non-SQL pages: j/k navigate; Esc returns to the SQL page. Unhandled
    // keys fall through (Space menu, `:`, q quit still work everywhere).
    if state.page == Page::History && !state.space_prefix {
        let action = match key.code {
            KeyCode::Char('j') | KeyCode::Down => Some(Action::HistoryMove(true)),
            KeyCode::Char('k') | KeyCode::Up => Some(Action::HistoryMove(false)),
            KeyCode::Char('g') => Some(Action::HistorySelect(0)),
            KeyCode::Char('G') => Some(Action::HistorySelect(usize::MAX)),
            KeyCode::Enter => Some(Action::HistoryOpen),
            KeyCode::Char('y') => Some(Action::HistoryCopy),
            KeyCode::Char('p') => Some(Action::HistoryTogglePin),
            KeyCode::Char('a') => Some(Action::HistoryToggleScope),
            KeyCode::Char('/') => Some(Action::HistoryFilterStart),
            KeyCode::Esc => Some(Action::PageSwitch(Page::Sql)),
            _ => None,
        };
        if let Some(action) = action {
            return vec![action];
        }
    }

    if state.page == Page::Connections && !state.space_prefix {
        if let Some(form) = &state.conn_form {
            let action = if form.typing {
                match key.code {
                    KeyCode::Enter | KeyCode::Esc => Some(Action::ConnFormStopTyping),
                    KeyCode::Backspace => Some(Action::ConnFormBackspace),
                    KeyCode::Char(ch) => Some(Action::ConnFormChar(ch)),
                    _ => None,
                }
            } else {
                match key.code {
                    KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => {
                        Some(Action::ConnFormMove(true))
                    }
                    KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
                        Some(Action::ConnFormMove(false))
                    }
                    KeyCode::Char('i') => Some(Action::ConnFormStartTyping),
                    KeyCode::Enter if form.selected == pgx_ui::pages::CONN_SAVE_ROW => {
                        Some(Action::ConnFormSave)
                    }
                    KeyCode::Enter => Some(Action::ConnFormStartTyping),
                    KeyCode::Esc => Some(Action::ConnFormCancel),
                    _ => None,
                }
            };
            if let Some(action) = action {
                return vec![action];
            }
            if form.typing {
                return vec![Action::Tick];
            }
        } else {
            let action = match key.code {
                KeyCode::Char('j') | KeyCode::Down => Some(Action::ConnMove(true)),
                KeyCode::Char('k') | KeyCode::Up => Some(Action::ConnMove(false)),
                KeyCode::Char('g') => Some(Action::ConnSelect(0)),
                KeyCode::Char('G') => Some(Action::ConnSelect(usize::MAX)),
                KeyCode::Enter => Some(Action::ConnConnect),
                KeyCode::Char('r') => Some(Action::Reconnect),
                KeyCode::Char('n') => Some(Action::ConnNew),
                KeyCode::Char('e') => Some(Action::ConnEdit),
                KeyCode::Char('d') => Some(Action::ConnDelete),
                KeyCode::Esc => Some(Action::PageSwitch(Page::Sql)),
                _ => None,
            };
            if let Some(action) = action {
                return vec![action];
            }
        }
    }

    if state.page == Page::Settings && !state.space_prefix {
        let action = match key.code {
            KeyCode::Char('j') | KeyCode::Down => Some(Action::SettingsMove(true)),
            KeyCode::Char('k') | KeyCode::Up => Some(Action::SettingsMove(false)),
            KeyCode::Char('h') => Some(Action::SettingsAdjust(-1)),
            KeyCode::Char('l') => Some(Action::SettingsAdjust(1)),
            KeyCode::Enter => Some(Action::SettingsToggle),
            KeyCode::Esc => Some(Action::PageSwitch(Page::Sql)),
            _ => None,
        };
        if let Some(action) = action {
            return vec![action];
        }
    }

    if state.page == Page::Sql
        && state.focus == Pane::Results
        && state.panel_tab == pgx_ui::pages::PanelTab::Output
        && !state.space_prefix
    {
        return match key.code {
            KeyCode::Char('/') => vec![Action::NotificationsFilterStart],
            KeyCode::Char('c') => vec![Action::NotificationsClear],
            KeyCode::Esc => vec![Action::PanelSwitch(pgx_ui::pages::PanelTab::Results)],
            KeyCode::Char('[') | KeyCode::Char(']') | KeyCode::Tab | KeyCode::BackTab => {
                vec![Action::PanelSwitch(pgx_ui::pages::PanelTab::Results)]
            }
            _ => vec![],
        };
    }

    if state.page == Page::Sql
        && state.focus == Pane::Results
        && state.panel_tab == pgx_ui::pages::PanelTab::Results
        && !state.space_prefix
    {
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
            KeyCode::Left => Some(Action::GridMove { drow: 0, dcol: -1 }),
            KeyCode::Right => Some(Action::GridMove { drow: 0, dcol: 1 }),
            KeyCode::Char('g') => Some(Action::GridPrefix),
            KeyCode::Char('G') => Some(Action::GridGoto(true)),
            KeyCode::Char('0') | KeyCode::Char('H') => Some(Action::GridColumn(false)),
            KeyCode::Char('$') | KeyCode::Char('L') => Some(Action::GridColumn(true)),
            KeyCode::Char('s') => Some(Action::GridSort),
            KeyCode::Char('n') => Some(Action::GridNextMatch(true)),
            KeyCode::Char('N') => Some(Action::GridNextMatch(false)),
            KeyCode::Char('x') => Some(Action::GridToggleExpanded),
            KeyCode::Char('f') => Some(Action::GridToggleFreeze),
            KeyCode::Char('F') => Some(Action::GridToggleFilterOnly),
            KeyCode::Char('r') => Some(Action::GridToggleRowNumbers),
            KeyCode::Char('y') => Some(Action::GridCopyCell),
            KeyCode::Char('Y') => Some(Action::GridCopyRow),
            KeyCode::Char('e') => Some(Action::DataEditCell),
            KeyCode::Char('D') => Some(Action::DataDeleteRow),
            KeyCode::Char('c') => Some(Action::PickerOpenColumns),
            KeyCode::Char('p') => Some(Action::GridPinResult),
            KeyCode::Char('E') => Some(Action::GridExport(pgx_db::export::Format::Csv)),
            KeyCode::Char('P') => Some(Action::PagerOpen),
            KeyCode::Char('[') => {
                if state.results.len() > 1 {
                    Some(Action::ResultMove(-1))
                } else {
                    Some(Action::PanelSwitch(state.panel_tab.prev()))
                }
            }
            KeyCode::Char(']') => {
                if state.results.len() > 1 {
                    Some(Action::ResultMove(1))
                } else {
                    Some(Action::PanelSwitch(state.panel_tab.next()))
                }
            }
            KeyCode::Enter => Some(Action::GridInspect(true)),
            KeyCode::Char('/') => Some(Action::GridSearchStart),
            KeyCode::Esc => Some(Action::GridCancel),
            _ => None,
        };
        if let Some(action) = grid_action {
            return vec![action];
        }
    }

    if state.page == Page::Sql && state.focus == Pane::Tree && !state.space_prefix {
        if state.tree_prefix {
            return match key.code {
                KeyCode::Char('g') => vec![Action::TreeGoto { end: false }],
                _ => vec![Action::TreePrefix],
            };
        }
        let tree_action = match key.code {
            KeyCode::Char('j') => Some(Action::TreeMove { down: true }),
            KeyCode::Char('k') => Some(Action::TreeMove { down: false }),
            KeyCode::Left => Some(Action::TreeScrollHorizontal(-4)),
            KeyCode::Right => Some(Action::TreeScrollHorizontal(4)),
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
            KeyCode::Esc if state.tree_filtering => Some(Action::TreeFilterCancel),
            KeyCode::Esc => Some(Action::Tick),
            _ => None,
        };
        if let Some(action) = tree_action {
            return vec![action];
        }
    }

    let editor_focused = state.page == Page::Sql && state.focus == Pane::Editor;
    let editing = editor_focused && state.editor.mode == pgx_edit::mode::Mode::Insert;
    let normal_mode = !editor_focused || state.editor.mode == pgx_edit::mode::Mode::Normal;
    if key.code == KeyCode::Char(' ') && (ctrl || !editing) {
        return vec![Action::SpacePrefix];
    }
    if state.space_prefix {
        return match key.code {
            KeyCode::Char('r') => vec![Action::SpacePrefix, Action::Run(false)],
            KeyCode::Char('R') => vec![Action::SpacePrefix, Action::Run(true)],
            KeyCode::Char('t') => vec![
                Action::SpacePrefix,
                Action::PageSwitch(Page::Sql),
                Action::Focus(Pane::Tree),
            ],
            KeyCode::Char('h') => vec![Action::SpacePrefix, Action::PageSwitch(Page::History)],
            KeyCode::Char('d') => vec![Action::SpacePrefix, Action::SchemaMapOpen],
            KeyCode::Char('s') => vec![Action::SpacePrefix, Action::PickerOpenSnippets],
            KeyCode::Char('n') => vec![Action::SpacePrefix, Action::TabCreate],
            KeyCode::Char('w') => vec![Action::SpacePrefix, Action::TabClose],
            KeyCode::Char('e') => vec![
                Action::SpacePrefix,
                Action::GridExport(pgx_db::export::Format::Csv),
            ],
            KeyCode::Char('c') => {
                vec![Action::SpacePrefix, Action::PageSwitch(Page::Connections)]
            }
            KeyCode::Char(',') => vec![Action::SpacePrefix, Action::PageSwitch(Page::Settings)],
            KeyCode::Char('x') => vec![Action::SpacePrefix, Action::GridToggleExpanded],
            KeyCode::Char('z') => vec![Action::SpacePrefix, Action::ToggleMaximize],
            KeyCode::Char('?') => vec![Action::SpacePrefix, Action::HelpOpen],
            KeyCode::Char('p') => vec![Action::SpacePrefix, Action::PagerOpen],
            KeyCode::Char(ch @ '1'..='9') => {
                let index = ch as usize - '1' as usize;
                vec![Action::SpacePrefix, Action::TabSwitch(index)]
            }
            _ => vec![Action::SpacePrefix],
        };
    }

    // Tab / Shift-Tab cycle pane focus like a VS Code editor group; the
    // editor keeps Tab for indentation while inserting text.
    if !state.space_prefix && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) && !editing {
        let back = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
        return vec![Action::FocusCycle(back)];
    }

    // Shift+Left/Right scrolls long editor lines horizontally without moving
    // the cursor; plain arrows still move the caret.
    if editor_focused && shift && matches!(key.code, KeyCode::Left | KeyCode::Right) {
        let delta = if key.code == KeyCode::Left { -4 } else { 4 };
        return vec![Action::EditorScrollHorizontal(delta)];
    }

    match key.code {
        KeyCode::F(12) => vec![Action::ForcePanic],
        KeyCode::Enter if state.connection_lost => vec![Action::Reconnect],
        KeyCode::Enter if ctrl || alt => {
            if state.pending_confirm.is_some() {
                vec![Action::RunConfirmed]
            } else {
                vec![Action::Run(false)]
            }
        }
        KeyCode::Char('?') if !editing => vec![Action::HelpOpen],
        KeyCode::Char('q') if normal_mode => vec![Action::Quit],
        KeyCode::Char('c') if ctrl => {
            if state.running {
                vec![Action::CancelQuery]
            } else {
                vec![Action::Quit]
            }
        }
        KeyCode::Char(':') if normal_mode => {
            vec![Action::SetMode(Mode::Command), Action::CommandClear]
        }
        _ if editor_focused => to_edit_key(key)
            .map(|mapped| vec![Action::EditorKey(mapped)])
            .unwrap_or_else(|| vec![Action::Tick]),
        _ => vec![Action::Tick],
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
        KeyCode::Delete => EditKey::Delete,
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
    let mut actions = mouse_actions_inner(mouse, state, rects, size);
    if actions.is_empty() {
        return actions;
    }
    if matches!(mouse.kind, MouseEventKind::Down(_)) {
        actions.push(Action::MouseDown);
    }
    actions
}

fn context_menu_rect(state: &AppState, size: (u16, u16)) -> ratatui::layout::Rect {
    let area = ratatui::layout::Rect::new(0, 0, size.0, size.1);
    let label_width = state
        .context
        .items
        .iter()
        .map(|item| item.label.len())
        .max()
        .unwrap_or(0);
    let width = (label_width as u16 + 4).min(area.width);
    let height = (state.context.items.len() as u16 + 2).min(area.height);
    let x = state
        .context
        .x
        .min(area.x + area.width.saturating_sub(width));
    let y = state
        .context
        .y
        .min(area.y + area.height.saturating_sub(height));
    ratatui::layout::Rect {
        x,
        y,
        width,
        height,
    }
}

fn mouse_actions_inner(
    mouse: MouseEvent,
    state: &AppState,
    rects: &LayoutRects,
    size: (u16, u16),
) -> Vec<Action> {
    // Modal overlays absorb mouse input so background panes/page do not
    // change underneath them.
    if state.help_open || state.pager.open || state.picker.open {
        return vec![];
    }
    if state.context.open {
        if !matches!(
            mouse.kind,
            MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Down(MouseButton::Right)
        ) {
            return vec![];
        }
        let rect = context_menu_rect(state, size);
        if !in_rect(rect, mouse.column, mouse.row) {
            return vec![Action::ContextClose];
        }
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && mouse.row > rect.y
            && mouse.column > rect.x
            && mouse.column < rect.x + rect.width.saturating_sub(1)
        {
            let index = (mouse.row - (rect.y + 1)) as usize;
            if index < state.context.items.len() {
                return vec![Action::ContextSelect(index), Action::ContextAccept];
            }
        }
        return vec![];
    }

    let border_x = rects.tree.x + rects.tree.width;
    let editor_border_x = rects.editor.x + rects.editor.width;
    // Second click on the same cell within 400 ms counts as a double click.
    let double = state.last_click.is_some_and(|(at, x, y)| {
        at.elapsed() < std::time::Duration::from_millis(400) && x == mouse.column && y == mouse.row
    });

    // Top page tabs and the non-SQL pages are handled before pane logic:
    // their rects overlap the SQL panes underneath.
    if mouse.kind == MouseEventKind::Down(MouseButton::Left)
        && in_rect(rects.tabs, mouse.column, mouse.row)
    {
        return page_at(rects.tabs, mouse.column, mouse.row)
            .map(|page| vec![Action::PageSwitch(page)])
            .unwrap_or_default();
    }
    if state.page == Page::Schema {
        return match mouse.kind {
            MouseEventKind::ScrollUp => vec![Action::SchemaMapPan { dx: 0, dy: -3 }],
            MouseEventKind::ScrollDown => vec![Action::SchemaMapPan { dx: 0, dy: 3 }],
            MouseEventKind::Down(MouseButton::Left) => {
                let area = pgx_ui::layout::content_area(rects);
                if let Some(index) = pgx_ui::schema_map::card_at(
                    area,
                    &state.schema_map,
                    &state.schema_graph,
                    mouse.column,
                    mouse.row,
                ) {
                    let mut actions =
                        vec![Action::SchemaMapDragEnd, Action::SchemaMapSelect(index)];
                    if double {
                        actions.push(Action::SchemaMapQuery);
                    }
                    actions
                } else {
                    vec![Action::SchemaMapDrag {
                        x: mouse.column,
                        y: mouse.row,
                    }]
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => vec![Action::SchemaMapDrag {
                x: mouse.column,
                y: mouse.row,
            }],
            MouseEventKind::Up(MouseButton::Left) => vec![Action::SchemaMapDragEnd],
            MouseEventKind::Down(MouseButton::Right) => {
                let area = pgx_ui::layout::content_area(rects);
                pgx_ui::schema_map::card_at(
                    area,
                    &state.schema_map,
                    &state.schema_graph,
                    mouse.column,
                    mouse.row,
                )
                .map(|table| Action::SchemaContextOpen {
                    x: mouse.column,
                    y: mouse.row,
                    table,
                })
                .into_iter()
                .collect()
            }
            _ => vec![],
        };
    }
    if state.page == Page::History && mouse.kind == MouseEventKind::Down(MouseButton::Left) {
        if in_rect(rects.tree, mouse.column, mouse.row) {
            let visible = rects.tree.height.saturating_sub(2) as usize;
            let start = state
                .history_selected
                .saturating_sub(visible.saturating_sub(1).min(state.history_selected));
            let index = start + (mouse.row.saturating_sub(rects.tree.y + 1)) as usize;
            let mut actions = vec![Action::Focus(Pane::Tree), Action::HistorySelect(index)];
            if double {
                actions.push(Action::HistoryOpen);
            }
            return actions;
        }
        if in_rect(rects.main, mouse.column, mouse.row) {
            let mut actions = vec![Action::Focus(Pane::Results)];
            if double {
                actions.push(Action::HistoryOpen);
            }
            return actions;
        }
    }
    if state.page == Page::Settings && mouse.kind == MouseEventKind::Down(MouseButton::Left) {
        let area = pgx_ui::layout::content_area(rects);
        if in_rect(area, mouse.column, mouse.row) {
            let index = (mouse.row.saturating_sub(area.y + 1)) as usize / 2;
            return vec![Action::Focus(Pane::Results), Action::SettingsSelect(index)];
        }
    }
    if state.page == Page::Connections && mouse.kind == MouseEventKind::Down(MouseButton::Left) {
        if state.conn_form.is_some() {
            if in_rect(rects.main, mouse.column, mouse.row) {
                let index = (mouse.row.saturating_sub(rects.main.y + 1)) as usize;
                return vec![Action::Focus(Pane::Results), Action::ConnFormSelect(index)];
            }
            // The form owns the cursor; clicks on the saved list do nothing
            // until the form is saved or cancelled.
            return vec![];
        } else {
            if in_rect(rects.tree, mouse.column, mouse.row) {
                let index = (mouse.row.saturating_sub(rects.tree.y + 1)) as usize;
                let mut actions = vec![Action::Focus(Pane::Tree), Action::ConnSelect(index)];
                if double {
                    actions.push(Action::ConnConnect);
                }
                return actions;
            }
            // The main pane is read-only connection details; the saved-list
            // cursor lives only in the sidebar.
        }
    }
    if matches!(
        mouse.kind,
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
    ) && state.page == Page::History
        && (in_rect(rects.tree, mouse.column, mouse.row)
            || in_rect(rects.main, mouse.column, mouse.row))
    {
        return vec![Action::HistoryMove(
            mouse.kind == MouseEventKind::ScrollDown,
        )];
    }
    if matches!(
        mouse.kind,
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
    ) && state.page == Page::Settings
        && (in_rect(rects.tree, mouse.column, mouse.row)
            || in_rect(rects.main, mouse.column, mouse.row))
    {
        return vec![Action::SettingsMove(
            mouse.kind == MouseEventKind::ScrollDown,
        )];
    }

    match mouse.kind {
        MouseEventKind::Down(MouseButton::Right)
            if state.page == Page::Sql && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            let mut actions = vec![
                Action::Focus(Pane::Results),
                Action::ContextOpen {
                    x: mouse.column,
                    y: mouse.row,
                },
            ];
            if let Some((row, col)) =
                state
                    .grid
                    .cell_at_point(rects.results, mouse.column, mouse.row)
            {
                actions.insert(1, Action::GridPointer { row, col });
            }
            actions
        }
        MouseEventKind::Down(MouseButton::Left) | MouseEventKind::Drag(MouseButton::Left) => {
            if state.page == Page::Sql
                && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                && in_rect(rects.editor_tabs, mouse.column, mouse.row)
            {
                match pgx_ui::tabs::tab_at(&state.tabs, rects.editor_tabs, mouse.column, mouse.row)
                {
                    Some(index) if index < state.tabs.len() => {
                        let mut actions =
                            vec![Action::Focus(Pane::Editor), Action::TabSwitch(index)];
                        if double {
                            actions.push(Action::TabRenameStart);
                        }
                        actions
                    }
                    Some(_) => vec![Action::Focus(Pane::Editor), Action::TabCreate],
                    None => vec![Action::Focus(Pane::Editor)],
                }
            } else if state.page == Page::Sql
                && mouse.kind == MouseEventKind::Down(MouseButton::Left)
                && in_rect(rects.panel_tabs, mouse.column, mouse.row)
            {
                match panel_tab_at(rects.panel_tabs, mouse.column, mouse.row) {
                    Some(tab) => vec![Action::Focus(Pane::Results), Action::PanelSwitch(tab)],
                    None => vec![Action::Focus(Pane::Results)],
                }
            } else if mouse.column.abs_diff(border_x) <= 1
                && mouse.row > rects.tabs.y
                && mouse.row < rects.hint.y
            {
                let width = if mouse.kind == MouseEventKind::Down(MouseButton::Left) && double {
                    0.20
                } else {
                    f32::from(mouse.column) / f32::from(size.0.max(1))
                };
                vec![Action::ResizeTree(width)]
            } else if mouse.column.abs_diff(editor_border_x) <= 1
                && mouse.column > border_x
                && mouse.row > rects.tabs.y
                && mouse.row < rects.hint.y
            {
                let left = f32::from(rects.editor.x);
                let span = f32::from(rects.results.x + rects.results.width) - left;
                let width = if mouse.kind == MouseEventKind::Down(MouseButton::Left) && double {
                    0.50
                } else {
                    (f32::from(mouse.column) - left) / span.max(1.0)
                };
                vec![Action::ResizeEditor(width)]
            } else if in_rect(rects.editor, mouse.column, mouse.row) {
                let index = pgx_ui::editor::char_at_point(
                    &state.editor,
                    rects.editor,
                    mouse.column,
                    mouse.row,
                    state.editor.scroll,
                );
                vec![
                    Action::Focus(Pane::Editor),
                    if double {
                        Action::EditorSelectWord(index)
                    } else {
                        Action::EditorPointer {
                            index,
                            extend: mouse.kind == MouseEventKind::Drag(MouseButton::Left),
                        }
                    },
                ]
            } else if in_rect(rects.results, mouse.column, mouse.row) {
                if mouse.kind == MouseEventKind::Drag(MouseButton::Left)
                    && let Some(col) =
                        state
                            .grid
                            .border_at_point(rects.results, mouse.column, mouse.row)
                {
                    vec![
                        Action::Focus(Pane::Results),
                        Action::GridResize { col, delta: 1 },
                    ]
                } else if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && mouse.column > rects.results.x
                    && let Some(col) =
                        state
                            .grid
                            .border_at_point(rects.results, mouse.column, mouse.row)
                {
                    let mut actions = vec![
                        Action::Focus(Pane::Results),
                        Action::GridPointer {
                            row: state.grid.row,
                            col,
                        },
                    ];
                    if double {
                        actions.push(Action::GridAutoFitColumn(col));
                    }
                    actions
                } else if let Some((row, col)) =
                    state
                        .grid
                        .cell_at_point(rects.results, mouse.column, mouse.row)
                {
                    let mut actions = vec![
                        Action::Focus(Pane::Results),
                        Action::GridPointer { row, col },
                    ];
                    if double {
                        actions.push(Action::GridInspect(true));
                    }
                    actions
                } else {
                    vec![Action::Focus(Pane::Results)]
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
        MouseEventKind::ScrollUp
            if state.page == Page::Sql && in_rect(rects.editor, mouse.column, mouse.row) =>
        {
            vec![Action::EditorScroll(-1)]
        }
        MouseEventKind::ScrollDown
            if state.page == Page::Sql && in_rect(rects.editor, mouse.column, mouse.row) =>
        {
            vec![Action::EditorScroll(1)]
        }
        MouseEventKind::ScrollUp
            if state.page == Page::Sql && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            vec![Action::GridMove { drow: -1, dcol: 0 }]
        }
        MouseEventKind::ScrollDown
            if state.page == Page::Sql && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            vec![Action::GridMove { drow: 1, dcol: 0 }]
        }
        MouseEventKind::ScrollUp
            if state.page == Page::Sql && in_rect(rects.tree, mouse.column, mouse.row) =>
        {
            vec![Action::TreeMove { down: false }]
        }
        MouseEventKind::ScrollDown
            if state.page == Page::Sql && in_rect(rects.tree, mouse.column, mouse.row) =>
        {
            vec![Action::TreeMove { down: true }]
        }
        MouseEventKind::ScrollLeft
            if state.page == Page::Sql && in_rect(rects.editor, mouse.column, mouse.row) =>
        {
            vec![Action::EditorScrollHorizontal(-4)]
        }
        MouseEventKind::ScrollRight
            if state.page == Page::Sql && in_rect(rects.editor, mouse.column, mouse.row) =>
        {
            vec![Action::EditorScrollHorizontal(4)]
        }
        MouseEventKind::ScrollLeft
            if state.page == Page::Sql && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            vec![Action::GridMove { drow: 0, dcol: -1 }]
        }
        MouseEventKind::ScrollRight
            if state.page == Page::Sql && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            vec![Action::GridMove { drow: 0, dcol: 1 }]
        }
        MouseEventKind::ScrollLeft
            if state.page == Page::Sql && in_rect(rects.tree, mouse.column, mouse.row) =>
        {
            vec![Action::TreeScrollHorizontal(-4)]
        }
        MouseEventKind::ScrollRight
            if state.page == Page::Sql && in_rect(rects.tree, mouse.column, mouse.row) =>
        {
            vec![Action::TreeScrollHorizontal(4)]
        }
        MouseEventKind::ScrollDown
        | MouseEventKind::ScrollUp
        | MouseEventKind::ScrollLeft
        | MouseEventKind::ScrollRight => vec![Action::Redraw],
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
    use pgx_edit::command::Command;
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
    fn colon_in_insert_mode_is_text_not_command() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.editor.set_mode(pgx_edit::mode::Mode::Insert);
        let actions = from_event(
            key(KeyCode::Char(':'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(!matches!(actions[0], Action::SetMode(Mode::Command)));
    }

    #[test]
    fn ctrl_w_unknown_key_clears_pane_prefix() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::PanePrefix);
        assert!(state.pane_prefix);
        let actions = from_event(
            key(KeyCode::Char('q'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::PanePrefix));
        state.reduce(actions[0].clone());
        assert!(!state.pane_prefix);
    }

    #[test]
    fn result_switch_keys_map_to_result_move() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState {
            results: vec![
                pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO),
                pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO),
            ],
            ..AppState::default()
        };
        state.reduce(Action::Focus(pgx_ui::layout::Pane::Results));
        let next = from_event(
            key(KeyCode::Char(']'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(next[0], Action::ResultMove(1)));
        let prev = from_event(
            key(KeyCode::Char('['), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(prev[0], Action::ResultMove(-1)));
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
                column: rects.tree.x + 1,
                row: rects.tree.y + 1,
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

    #[test]
    fn click_focuses_editor() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: rects.editor.x + 2,
                row: rects.editor.y + 2,
                modifiers: KeyModifiers::NONE,
            }),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::Focus(pgx_ui::layout::Pane::Editor)
        ));
    }

    #[test]
    fn click_focuses_results() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: rects.results.x + 2,
                row: rects.results.y + 2,
                modifiers: KeyModifiers::NONE,
            }),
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
    fn ctrl_enter_runs_like_alt_enter() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            key(KeyCode::Enter, KeyModifiers::CONTROL),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::Run(false)));
    }

    #[test]
    fn right_click_opens_the_context_menu() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Right),
                column: rects.results.x + 4,
                row: rects.results.y + 3,
                modifiers: KeyModifiers::NONE,
            }),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::Focus(pgx_ui::layout::Pane::Results)
        ));
        assert!(matches!(actions[1], Action::GridPointer { .. }));
        assert!(matches!(actions[2], Action::ContextOpen { .. }));
    }

    #[test]
    fn second_click_within_window_selects_a_word() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState {
            last_click: Some((
                std::time::Instant::now(),
                rects.editor.x + 6,
                rects.editor.y + 1,
            )),
            ..AppState::default()
        };
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: rects.editor.x + 6,
                row: rects.editor.y + 1,
                modifiers: KeyModifiers::NONE,
            }),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[1], Action::EditorSelectWord(_)));
    }

    #[test]
    fn alt_digit_switches_page() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            key(KeyCode::Char('3'), KeyModifiers::ALT),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::PageSwitch(pgx_ui::pages::Page::Connections)
        ));
    }

    #[test]
    fn space_c_opens_connections_page() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::SpacePrefix);
        let actions = from_event(
            key(KeyCode::Char('c'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[1],
            Action::PageSwitch(pgx_ui::pages::Page::Connections)
        ));
    }

    #[test]
    fn click_on_page_tab_switches_page() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: 20,
                row: rects.tabs.y,
                modifiers: KeyModifiers::NONE,
            }),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::PageSwitch(pgx_ui::pages::Page::History)
        ));
    }

    #[test]
    fn click_on_panel_output_tab_switches_panel() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: rects.panel_tabs.x + 7,
                row: rects.panel_tabs.y,
                modifiers: KeyModifiers::NONE,
            }),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::Focus(pgx_ui::layout::Pane::Results)
        ));
        assert!(matches!(
            actions[1],
            Action::PanelSwitch(pgx_ui::pages::PanelTab::Output)
        ));
    }

    #[test]
    fn tab_cycles_pane_focus() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        assert_eq!(state.focus, pgx_ui::layout::Pane::Editor);
        let actions = from_event(
            key(KeyCode::Tab, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::FocusCycle(false)));
        state.reduce(Action::FocusCycle(false));
        assert_eq!(state.focus, pgx_ui::layout::Pane::Results);
        state.reduce(Action::FocusCycle(false));
        assert_eq!(state.focus, pgx_ui::layout::Pane::Tree);
        state.reduce(Action::FocusCycle(false));
        assert_eq!(state.focus, pgx_ui::layout::Pane::Editor);
        // Shift-Tab walks backwards.
        let actions = from_event(
            key(KeyCode::BackTab, KeyModifiers::SHIFT),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::FocusCycle(true)));
        state.reduce(Action::FocusCycle(true));
        assert_eq!(state.focus, pgx_ui::layout::Pane::Tree);
    }

    #[test]
    fn tab_inserts_in_editor_insert_mode() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::EditorCommand(Command::Mode(
            pgx_edit::mode::Mode::Insert,
        )));
        let actions = from_event(
            key(KeyCode::Tab, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::EditorKey(_)));
    }

    #[test]
    fn bracket_keys_switch_results_and_output_panel() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::Focus(pgx_ui::layout::Pane::Results));
        let actions = from_event(
            key(KeyCode::Char(']'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::PanelSwitch(pgx_ui::pages::PanelTab::Output)
        ));
        state.reduce(actions[0].clone());
        let actions = from_event(
            key(KeyCode::Char('['), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::PanelSwitch(pgx_ui::pages::PanelTab::Results)
        ));
    }

    #[test]
    fn connections_form_keys_type_into_fields() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::PageSwitch(pgx_ui::pages::Page::Connections));
        let actions = from_event(
            key(KeyCode::Char('n'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::ConnNew));
        state.reduce(Action::ConnNew);
        let actions = from_event(
            key(KeyCode::Char('i'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::ConnFormStartTyping));
        state.reduce(Action::ConnFormStartTyping);
        let actions = from_event(
            key(KeyCode::Char('d'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::ConnFormChar('d')));
        state.reduce(Action::ConnFormChar('d'));
        assert_eq!(
            state.conn_form.as_ref().map(|f| f.values[0].as_str()),
            Some("d")
        );
        // Enter while typing stops typing (and parses the url) instead of saving.
        let actions = from_event(
            key(KeyCode::Enter, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::ConnFormStopTyping));
    }

    #[test]
    fn connections_form_paste_fills_url_row() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::PageSwitch(pgx_ui::pages::Page::Connections));
        state.reduce(Action::ConnNew);
        state.reduce(Action::ConnFormStartTyping);
        let actions = from_event(
            Event::Paste("postgres://ada@localhost:5432/app\n".into()),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::ConnFormText(_)));
        state.reduce(actions[0].clone());
        state.reduce(Action::ConnFormStopTyping);
        let form = state.conn_form.as_ref().expect("form open");
        assert_eq!(form.values[pgx_ui::pages::CONN_NAME], "app");
        assert_eq!(form.values[pgx_ui::pages::CONN_USER], "ada");
        assert_eq!(form.values[pgx_ui::pages::CONN_URL], "");
    }

    #[test]
    fn escape_in_normal_mode_does_not_quit() {
        let state = AppState::default();
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let actions = from_event(
            key(KeyCode::Esc, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(!actions.iter().any(|action| matches!(action, Action::Quit)));
    }

    #[test]
    fn context_menu_keys_move_and_accept() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::ContextOpen { x: 5, y: 5 });
        assert!(matches!(
            from_event(
                key(KeyCode::Char('j'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::ContextMove(true)
        ));
        assert!(matches!(
            from_event(
                key(KeyCode::Enter, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::ContextAccept
        ));
        assert!(matches!(
            from_event(
                key(KeyCode::Esc, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::ContextClose
        ));
    }
}
