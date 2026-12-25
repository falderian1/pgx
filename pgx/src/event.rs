use crate::action::{Action, AppState, Mode};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use pgx_edit::{command::Command, keymap::Key as EditKey};
use pgx_ui::layout::{Divider, LayoutRects, Pane, pane_at};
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
    if state.help_open && state.help_searching {
        return plain(&text)
            .into_iter()
            .map(Action::HelpSearchChar)
            .collect();
    }
    if state.page == Page::Schema && state.schema_map.filtering {
        return plain(&text)
            .into_iter()
            .map(Action::SchemaMapFilterChar)
            .collect();
    }
    if state
        .snippet_manager
        .as_ref()
        .is_some_and(|manager| manager.editing.is_some())
    {
        return plain(&text)
            .into_iter()
            .map(Action::SnippetManagerChar)
            .collect();
    }
    if state.export_dialog.is_some() {
        return plain(&text)
            .into_iter()
            .map(Action::ExportDialogChar)
            .collect();
    }
    if state.copy_wizard.is_some() {
        return plain(&text)
            .into_iter()
            .map(Action::CopyWizardChar)
            .collect();
    }
    if state.help_open
        || state.context.open
        || state.pending_confirm.is_some()
        || state.export_dialog.is_some()
        || state.copy_wizard.is_some()
        || state.snippet_manager.is_some()
        || state.keymap_editor.is_some()
        || state.macro_manager.is_some()
        || state.page == Page::Schema
    {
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

    // Captured text inputs and modal overlays own their keys before any
    // pane/page shortcut (Ctrl-w, Alt-1..5, grid/tree/editor keymaps).
    if state.mode == Mode::Command {
        if let Some(actions) = prompt_key(state, "command", key) {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::CommandInsert(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.copy_running && keymap_id(state, "copy", key) == Some("cancel") {
        return vec![Action::CancelCopy];
    }

    if state.grid_searching {
        if let Some(actions) = prompt_key(state, "grid-search", key) {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::GridSearchChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.notifications_filtering {
        if let Some(actions) = prompt_key(state, "notifications-filter", key) {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::NotificationsFilterChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.tree_filtering {
        if let Some(actions) = prompt_key(state, "tree-filter", key) {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::TreeFilterChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.history_filtering {
        if let Some(actions) = prompt_key(state, "history-filter", key) {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::HistoryFilterChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.page == Page::Connections && state.conn_form.as_ref().is_some_and(|form| form.typing) {
        if let Some(actions) = prompt_key(state, "conn-form", key) {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::ConnFormChar(ch)],
            _ => vec![Action::Tick],
        };
    }

    if state.editor_searching {
        if let Some(actions) = prompt_key(state, "editor-search", key) {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::EditorKey(EditKey::Char(ch))],
            _ => vec![],
        };
    }

    if state.context.open {
        if let Some(id) = keymap_id(state, "context-menu", key)
            && let Some(actions) = dispatch_scope(state, "context-menu", id, key)
        {
            return actions;
        }
        return vec![Action::ContextClose];
    }

    if let Some(editor) = &state.keymap_editor {
        if ctrl && key.code == KeyCode::Char('c') {
            return vec![Action::KeymapEditorCancel];
        }
        if editor.capturing {
            return match app_key(key) {
                Some(captured) => vec![Action::KeymapEditorCaptureKey(captured)],
                None => vec![],
            };
        }
        if let Some(id) = keymap_id(state, "keymap-editor", key)
            && let Some(actions) = dispatch_scope(state, "keymap-editor", id, key)
        {
            return actions;
        }
        return vec![];
    }

    if let Some(manager) = &state.snippet_manager {
        if manager.editing.is_some() {
            if let Some(id) = keymap_id(state, "snippet-edit", key)
                && let Some(actions) = dispatch_scope(state, "snippet-edit", id, key)
            {
                return actions;
            }
            return match key.code {
                KeyCode::Char(ch) if !ctrl && !alt => vec![Action::SnippetManagerChar(ch)],
                _ => vec![],
            };
        }
        if let Some(id) = keymap_id(state, "snippet-manager", key)
            && let Some(actions) = dispatch_scope(state, "snippet-manager", id, key)
        {
            return actions;
        }
        return vec![];
    }

    if state.macro_manager.is_some() {
        if let Some(id) = keymap_id(state, "macro-manager", key)
            && let Some(actions) = dispatch_scope(state, "macro-manager", id, key)
        {
            return actions;
        }
        return vec![];
    }

    if state.export_dialog.is_some() {
        if let Some(id) = keymap_id(state, "export-dialog", key)
            && let Some(actions) = dispatch_scope(state, "export-dialog", id, key)
        {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::ExportDialogChar(ch)],
            _ => vec![],
        };
    }

    if state.copy_wizard.is_some() {
        if let Some(id) = keymap_id(state, "copy-wizard", key)
            && let Some(actions) = dispatch_scope(state, "copy-wizard", id, key)
        {
            return actions;
        }
        if let Some(wizard) = &state.copy_wizard {
            let action = match key.code {
                KeyCode::Char('i') | KeyCode::Char('e') if wizard.field == 0 && !ctrl && !alt => {
                    Some(Action::CopyWizardCycleDirection)
                }
                KeyCode::Char('f') if wizard.field == 1 && !ctrl && !alt => {
                    Some(Action::CopyWizardCycleFormat)
                }
                KeyCode::Char(ch) if !ctrl && !alt => Some(Action::CopyWizardChar(ch)),
                _ => None,
            };
            if let Some(action) = action {
                return vec![action];
            }
        }
        return vec![];
    }

    if state.pending_confirm.is_some() {
        return match keymap_id(state, "confirm", key) {
            Some("accept") => vec![Action::ConfirmDangerous],
            Some("cancel") => vec![Action::CancelDangerous],
            _ => vec![],
        };
    }

    if state.page == Page::Schema
        && !state.space_prefix
        && !state.help_open
        && !state.pager.open
        && !state.picker.open
    {
        if state.schema_map.filtering {
            if let Some(actions) = prompt_key(state, "schema-map-filter", key) {
                return actions;
            }
            return match key.code {
                KeyCode::Char(ch) if !ctrl && !alt => vec![Action::SchemaMapFilterChar(ch)],
                _ => vec![],
            };
        }
        if let Some(id) = keymap_id(state, "schema-map", key)
            && let Some(actions) = dispatch_scope(state, "schema-map", id, key)
        {
            return actions;
        }
    }

    if state.help_open {
        if state.help_searching {
            if let Some(actions) = prompt_key(state, "help-search", key) {
                return actions;
            }
            return match key.code {
                KeyCode::Char(ch) if !ctrl && !alt => vec![Action::HelpSearchChar(ch)],
                _ => vec![],
            };
        }
        if let Some(id) = keymap_id(state, "help", key)
            && let Some(actions) = dispatch_scope(state, "help", id, key)
        {
            return actions;
        }
        return vec![];
    }

    if state.pager.open {
        if state.pager.searching {
            if let Some(actions) = prompt_key(state, "pager-search", key) {
                return actions;
            }
            return match key.code {
                KeyCode::Char(ch) if !ctrl && !alt => vec![Action::PagerSearchChar(ch)],
                _ => vec![],
            };
        }
        if let Some(id) = keymap_id(state, "pager", key)
            && let Some(actions) = dispatch_scope(state, "pager", id, key)
        {
            return actions;
        }
        return vec![];
    }

    if state.picker.open {
        if let Some(id) = keymap_id(state, "picker", key)
            && let Some(actions) = dispatch_scope(state, "picker", id, key)
        {
            return actions;
        }
        return match key.code {
            KeyCode::Char(ch) if !ctrl && !alt => vec![Action::PickerChar(ch)],
            _ => vec![],
        };
    }

    if state.connecting && keymap_id(state, "connecting", key) == Some("cancel") {
        return vec![Action::CancelConnect];
    }

    if let Some(id) = keymap_id(state, "global", key) {
        match id {
            "picker-commands" => return vec![Action::PickerOpenCommands],
            "pane-prefix" => return vec![Action::PanePrefix],
            "page-1" | "page-2" | "page-3" | "page-4" | "page-5" => {
                let index = id.trim_start_matches("page-").parse::<usize>().unwrap_or(0);
                if let Some(page) = index.checked_sub(1).and_then(|i| Page::ALL.get(i)) {
                    return vec![Action::PageSwitch(*page)];
                }
            }
            _ => {}
        }
    }

    if state.pane_prefix {
        if let Some(id) = keymap_id(state, "pane", key)
            && let Some(actions) = dispatch_scope(state, "pane", id, key)
        {
            return actions;
        }
        return vec![Action::PanePrefix, Action::Redraw];
    }

    // Non-SQL pages: j/k navigate; Esc returns to the SQL page. Unhandled
    // keys fall through (Space menu, `:`, q quit still work everywhere).
    if state.page == Page::History
        && !state.space_prefix
        && let Some(id) = keymap_id(state, "history", key)
        && let Some(actions) = dispatch_scope(state, "history", id, key)
    {
        return actions;
    }

    if state.page == Page::Connections && !state.space_prefix {
        if let Some(form) = &state.conn_form {
            if let Some(id) = keymap_id(state, "conn-form-nav", key) {
                let actions = match id {
                    "move-down" => vec![Action::ConnFormMove(true)],
                    "move-up" => vec![Action::ConnFormMove(false)],
                    "start-typing" => vec![Action::ConnFormStartTyping],
                    "enter" if form.selected == pgx_ui::pages::CONN_SAVE_ROW => {
                        vec![Action::ConnFormSave]
                    }
                    "enter" => vec![Action::ConnFormStartTyping],
                    "cancel" => vec![Action::ConnFormCancel],
                    _ => vec![],
                };
                if !actions.is_empty() {
                    return actions;
                }
            }
        } else if let Some(id) = keymap_id(state, "connections", key)
            && let Some(actions) = dispatch_scope(state, "connections", id, key)
        {
            return actions;
        }
    }

    if state.page == Page::Settings
        && !state.space_prefix
        && let Some(id) = keymap_id(state, "settings", key)
        && let Some(actions) = dispatch_scope(state, "settings", id, key)
    {
        return actions;
    }

    if state.page == Page::Sql
        && state.focus == Pane::Results
        && state.panel_tab == pgx_ui::pages::PanelTab::Output
        && !state.space_prefix
        && let Some(id) = keymap_id(state, "output", key)
        && let Some(actions) = dispatch_scope(state, "output", id, key)
    {
        return actions;
    }

    if state.page == Page::Sql
        && state.focus == Pane::Results
        && state.panel_tab == pgx_ui::pages::PanelTab::Results
        && !state.space_prefix
    {
        if state.grid_prefix {
            let mut seq = vec![KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE), key];
            let go_top = keymap_seq(state, "grid", &seq);
            seq.clear();
            return match go_top {
                Some("goto-top") => vec![Action::GridPrefix, Action::GridGoto(false)],
                _ => vec![Action::GridPrefix],
            };
        }
        if let Some(id) = keymap_id(state, "grid", key)
            && let Some(actions) = dispatch_scope(state, "grid", id, key)
        {
            return actions;
        }
    }

    if state.page == Page::Sql && state.focus == Pane::Tree && !state.space_prefix {
        if state.tree_prefix {
            let seq = [KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE), key];
            return match keymap_seq(state, "tree", &seq) {
                Some("goto-top") => vec![Action::TreeGoto { end: false }],
                _ => vec![Action::TreePrefix],
            };
        }
        if let Some(id) = keymap_id(state, "tree", key)
            && let Some(actions) = dispatch_scope(state, "tree", id, key)
        {
            return actions;
        }
    }

    let editor_focused = state.page == Page::Sql && state.focus == Pane::Editor;
    let editing = editor_focused && state.editor.mode == pgx_edit::mode::Mode::Insert;
    let normal_mode = !editor_focused || state.editor.mode == pgx_edit::mode::Mode::Normal;
    if keymap_id(state, "global", key) == Some("space-prefix") && (ctrl || !editing) {
        return vec![Action::SpacePrefix];
    }
    if state.space_prefix {
        if let Some(id) = keymap_id(state, "space", key)
            && let Some(actions) = dispatch_scope(state, "space", id, key)
        {
            return actions;
        }
        return vec![Action::SpacePrefix];
    }

    // Tab / Shift-Tab cycle pane focus like a VS Code editor group; the
    // editor keeps Tab for indentation while inserting text.
    if !editing
        && let Some(id) = keymap_id(state, "global", key)
        && matches!(id, "focus-next" | "focus-prev")
    {
        return vec![Action::FocusCycle(id == "focus-prev")];
    }

    // Shift+Left/Right scrolls long editor lines horizontally without moving
    // the cursor; plain arrows still move the caret.
    if editor_focused
        && let Some(id) = keymap_id(state, "global", key)
        && matches!(id, "scroll-left" | "scroll-right")
    {
        let delta = if id == "scroll-left" { -4 } else { 4 };
        return vec![Action::EditorScrollHorizontal(delta)];
    }

    let global_id = keymap_id(state, "global", key);
    match global_id {
        Some("force-panic") => vec![Action::ForcePanic],
        Some("enter") if state.connection_lost => vec![Action::Reconnect],
        Some("run") => vec![Action::Run(false)],
        Some("enter") if editor_focused => to_edit_key(key)
            .map(|mapped| vec![Action::EditorKey(mapped)])
            .unwrap_or_else(|| vec![Action::Tick]),
        Some("help") if !editing => vec![Action::HelpOpen],
        Some("quit") if normal_mode => vec![Action::Quit],
        Some("cancel") => {
            if state.running {
                vec![Action::CancelQuery]
            } else if state.copy_running {
                vec![Action::CancelCopy]
            } else {
                vec![Action::Quit]
            }
        }
        Some("command-mode") if normal_mode => {
            vec![Action::SetMode(Mode::Command), Action::CommandClear]
        }
        _ if editor_focused => to_edit_key(key)
            .map(|mapped| vec![Action::EditorKey(mapped)])
            .unwrap_or_else(|| vec![Action::Tick]),
        _ => vec![Action::Tick],
    }
}

fn app_key(key: KeyEvent) -> Option<EditKey> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    Some(match key.code {
        KeyCode::Char(ch) if ctrl => EditKey::Ctrl(ch),
        KeyCode::Char(ch) if alt => EditKey::Alt(ch),
        KeyCode::Char(ch) => EditKey::Char(ch),
        KeyCode::Enter if ctrl => EditKey::CtrlEnter,
        KeyCode::Enter if alt => EditKey::AltEnter,
        KeyCode::Enter => EditKey::Enter,
        KeyCode::Tab => EditKey::Tab,
        KeyCode::BackTab => EditKey::BackTab,
        KeyCode::Backspace if ctrl => EditKey::CtrlBackspace,
        KeyCode::Backspace => EditKey::Backspace,
        KeyCode::Delete if ctrl => EditKey::CtrlDelete,
        KeyCode::Delete => EditKey::Delete,
        KeyCode::Esc => EditKey::Esc,
        KeyCode::Up => EditKey::Up,
        KeyCode::Down => EditKey::Down,
        KeyCode::Left if shift => EditKey::ShiftLeft,
        KeyCode::Left => EditKey::Left,
        KeyCode::Right if shift => EditKey::ShiftRight,
        KeyCode::Right => EditKey::Right,
        KeyCode::Home => EditKey::Home,
        KeyCode::End => EditKey::End,
        KeyCode::PageUp => EditKey::PageUp,
        KeyCode::PageDown => EditKey::PageDown,
        KeyCode::F(12) => EditKey::F12,
        _ => return None,
    })
}

fn keymap_id(state: &AppState, scope: &str, key: KeyEvent) -> Option<&'static str> {
    let key = app_key(key)?;
    state.global_keymap.lookup(scope, &[key])
}

fn keymap_seq(state: &AppState, scope: &str, keys: &[KeyEvent]) -> Option<&'static str> {
    let keys: Option<Vec<_>> = keys.iter().map(|key| app_key(*key)).collect();
    state.global_keymap.lookup(scope, &keys?)
}

fn prompt_key(state: &AppState, scope: &str, key: KeyEvent) -> Option<Vec<Action>> {
    let id = keymap_id(state, scope, key)?;
    let actions = match (scope, id) {
        ("command", "submit") => vec![Action::CommandSubmit],
        ("command", "cancel") => vec![Action::SetMode(Mode::Normal)],
        ("command", "backspace") => vec![Action::CommandBackspace],
        ("command", "next-field") => vec![Action::SnippetPromptMove(true)],
        ("command", "prev-field") => vec![Action::SnippetPromptMove(false)],
        ("grid-search", "submit") => vec![Action::GridSearchSubmit],
        ("grid-search", "cancel") => vec![Action::GridCancel],
        ("grid-search", "backspace") => vec![Action::GridSearchBackspace],
        ("notifications-filter", "submit") => vec![Action::NotificationsFilterSubmit],
        ("notifications-filter", "cancel") => vec![Action::NotificationsFilterCancel],
        ("notifications-filter", "backspace") => vec![Action::NotificationsFilterBackspace],
        ("tree-filter", "submit") => vec![Action::TreeFilterSubmit],
        ("tree-filter", "cancel") => vec![Action::TreeFilterCancel],
        ("tree-filter", "backspace") => vec![Action::TreeFilterBackspace],
        ("history-filter", "submit") => vec![Action::HistoryFilterSubmit],
        ("history-filter", "cancel") => vec![Action::HistoryFilterCancel],
        ("history-filter", "backspace") => vec![Action::HistoryFilterBackspace],
        ("schema-map-filter", "submit") => vec![Action::SchemaMapFilterSubmit],
        ("schema-map-filter", "cancel") => vec![Action::SchemaMapFilterCancel],
        ("schema-map-filter", "backspace") => vec![Action::SchemaMapFilterBackspace],
        ("conn-form", "stop") => vec![Action::ConnFormStopTyping],
        ("conn-form", "backspace") => vec![Action::ConnFormBackspace],
        ("editor-search", "enter") => vec![Action::EditorKey(EditKey::Enter)],
        ("editor-search", "cancel") => vec![Action::EditorKey(EditKey::Esc)],
        ("editor-search", "redo-search") => vec![Action::EditorKey(EditKey::Ctrl('r'))],
        ("editor-search", "tab") => vec![Action::EditorKey(EditKey::Tab)],
        ("editor-search", "backspace") => vec![Action::EditorKey(EditKey::Backspace)],
        ("help-search", "submit") => vec![Action::HelpSearchSubmit],
        ("help-search", "cancel") => vec![Action::HelpSearchCancel],
        ("help-search", "backspace") => vec![Action::HelpSearchBackspace],
        ("pager-search", "submit") => vec![Action::PagerSearchSubmit],
        ("pager-search", "cancel") => vec![Action::PagerSearchCancel],
        ("pager-search", "toggle-regex") => vec![Action::PagerSearchToggleRegex],
        ("pager-search", "toggle-case") => vec![Action::PagerSearchToggleCase],
        ("pager-search", "backspace") => vec![Action::PagerSearchBackspace],
        _ => return None,
    };
    Some(actions)
}

fn dispatch_scope(state: &AppState, scope: &str, id: &str, key: KeyEvent) -> Option<Vec<Action>> {
    let actions = match scope {
        "pane" => match id {
            "toggle-maximize" => vec![Action::PanePrefix, Action::ToggleMaximize],
            "toggle-tree" => vec![Action::PanePrefix, Action::ToggleTree],
            "shrink-sidebar" => vec![Action::PanePrefix, Action::ResizeTreeStep(-1)],
            "grow-sidebar" => vec![Action::PanePrefix, Action::ResizeTreeStep(1)],
            "shrink-editor" => vec![Action::PanePrefix, Action::ResizeEditorStep(-1)],
            "grow-editor" => vec![Action::PanePrefix, Action::ResizeEditorStep(1)],
            "tree" => vec![Action::Focus(Pane::Tree)],
            "results" => vec![Action::Focus(Pane::Results)],
            "editor" => vec![Action::Focus(Pane::Editor)],
            _ => return None,
        },
        "space" => {
            let action = match id {
                "run-selection" => Action::Run(false),
                "run-buffer" => Action::Run(true),
                "sql-editor" => {
                    return Some(vec![
                        Action::SpacePrefix,
                        Action::PageSwitch(Page::Sql),
                        Action::Focus(Pane::Editor),
                    ]);
                }
                "sql-tree" => {
                    return Some(vec![
                        Action::SpacePrefix,
                        Action::PageSwitch(Page::Sql),
                        Action::Focus(Pane::Tree),
                    ]);
                }
                "toggle-tree" => Action::ToggleTree,
                "history" => Action::PageSwitch(Page::History),
                "schema-map" => Action::SchemaMapOpen,
                "snippets" => Action::PickerOpenSnippets,
                "tab-new" => Action::TabCreate,
                "tab-close" => Action::TabClose,
                "export-csv" => Action::GridExport(pgx_db::export::Format::Csv),
                "connections" => Action::PageSwitch(Page::Connections),
                "settings" => Action::PageSwitch(Page::Settings),
                "toggle-expanded" => Action::GridToggleExpanded,
                "toggle-maximize" => Action::ToggleMaximize,
                "help" => Action::HelpOpen,
                "pager-open" => Action::PagerOpen,
                other => {
                    let digit = other.strip_prefix("tab-")?;
                    let index = digit.parse::<usize>().ok()?.checked_sub(1)?;
                    return Some(vec![Action::SpacePrefix, Action::TabSwitch(index)]);
                }
            };
            return Some(vec![Action::SpacePrefix, action]);
        }
        "grid" => match id {
            "move-down" => vec![Action::GridMove { drow: 1, dcol: 0 }],
            "move-up" => vec![Action::GridMove { drow: -1, dcol: 0 }],
            "move-left" => vec![Action::GridMove { drow: 0, dcol: -1 }],
            "move-right" => vec![Action::GridMove { drow: 0, dcol: 1 }],
            "prefix" => vec![Action::GridPrefix],
            "goto-top" => vec![Action::GridPrefix, Action::GridGoto(false)],
            "goto-bottom" => vec![Action::GridGoto(true)],
            "page-up" => vec![Action::GridScroll(-10)],
            "page-down" => vec![Action::GridScroll(10)],
            "col-start" => vec![Action::GridColumn(false)],
            "col-end" => vec![Action::GridColumn(true)],
            "sort" => vec![Action::GridSort],
            "next-match" => vec![Action::GridNextMatch(true)],
            "prev-match" => vec![Action::GridNextMatch(false)],
            "toggle-expanded" => vec![Action::GridToggleExpanded],
            "freeze" => vec![Action::GridToggleFreeze],
            "filter-only" => vec![Action::GridToggleFilterOnly],
            "row-numbers" => vec![Action::GridToggleRowNumbers],
            "copy-cell" => vec![Action::GridCopyCell],
            "copy-row" => vec![Action::GridCopyRow],
            "range-select" => vec![Action::GridRangeToggle],
            "insert-row" => vec![Action::DataInsertRow],
            "duplicate-row" => vec![Action::DataDuplicateRow],
            "edit-cell" => vec![Action::DataEditCell],
            "delete-row" => vec![Action::DataDeleteRow],
            "columns-picker" => vec![Action::PickerOpenColumns],
            "pin-result" => vec![Action::GridPinResult],
            "collapse" => vec![Action::GridToggleCollapse],
            "export-csv" => vec![Action::GridExport(pgx_db::export::Format::Csv)],
            "sort-reset" => vec![Action::GridSortReset],
            "pager-open" => vec![Action::PagerOpen],
            "result-prev" => vec![if state.results.len() > 1 {
                Action::ResultMove(-1)
            } else {
                Action::PanelSwitch(state.panel_tab.prev())
            }],
            "result-next" => vec![if state.results.len() > 1 {
                Action::ResultMove(1)
            } else {
                Action::PanelSwitch(state.panel_tab.next())
            }],
            "inspect" => vec![Action::GridInspect(true)],
            "search-start" => vec![Action::GridSearchStart],
            "cancel" => vec![Action::GridCancel],
            _ => return None,
        },
        "tree" => match id {
            "move-down" => vec![Action::TreeMove { down: true }],
            "move-up" => vec![Action::TreeMove { down: false }],
            "left" => vec![Action::TreeScrollHorizontal(-4)],
            "right" => vec![Action::TreeScrollHorizontal(4)],
            "prefix" => vec![Action::TreePrefix],
            "goto-top" => vec![Action::TreeGoto { end: false }],
            "goto-bottom" => vec![Action::TreeGoto { end: true }],
            "toggle" => vec![Action::TreeToggle],
            "detail" => vec![Action::TreeDetail],
            "filter-start" => vec![Action::TreeFilterStart],
            "refresh" => vec![Action::TreeRefresh],
            "insert-select" => vec![Action::TreeInsertSelect],
            _ => return None,
        },
        "history" => match id {
            "move-down" => vec![Action::HistoryMove(true)],
            "move-up" => vec![Action::HistoryMove(false)],
            "select-first" => vec![Action::HistorySelect(0)],
            "select-last" => vec![Action::HistorySelect(usize::MAX)],
            "open" => vec![Action::HistoryOpen],
            "copy" => vec![Action::HistoryCopy],
            "toggle-pin" => vec![Action::HistoryTogglePin],
            "toggle-scope" => vec![Action::HistoryToggleScope],
            "filter-start" => vec![Action::HistoryFilterStart],
            "back" => vec![Action::PageSwitch(Page::Sql)],
            _ => return None,
        },
        "connections" => match id {
            "move-down" => vec![Action::ConnMove(true)],
            "move-up" => vec![Action::ConnMove(false)],
            "select-first" => vec![Action::ConnSelect(0)],
            "select-last" => vec![Action::ConnSelect(usize::MAX)],
            "connect" => vec![Action::ConnConnect],
            "reconnect" => vec![Action::Reconnect],
            "new" => vec![Action::ConnNew],
            "edit" => vec![Action::ConnEdit],
            "delete" => vec![Action::ConnDelete],
            "duplicate" => vec![Action::ConnDuplicate],
            "rename" => vec![Action::ConnRename],
            "test" => vec![Action::ConnTest],
            "copy-handle" => vec![Action::ConnCopyHandle],
            "back" => vec![Action::PageSwitch(Page::Sql)],
            _ => return None,
        },
        "settings" => match id {
            "move-down" => vec![Action::SettingsMove(true)],
            "move-up" => vec![Action::SettingsMove(false)],
            "adjust-left" => vec![Action::SettingsAdjust(-1)],
            "adjust-right" => vec![Action::SettingsAdjust(1)],
            "toggle" => vec![Action::SettingsToggle],
            "back" => vec![Action::PageSwitch(Page::Sql)],
            _ => return None,
        },
        "schema-map" => match id {
            "close" => vec![Action::SchemaMapClose],
            "pan-left" => vec![Action::SchemaMapPan { dx: -4, dy: 0 }],
            "pan-right" => vec![Action::SchemaMapPan { dx: 4, dy: 0 }],
            "pan-down" => vec![Action::SchemaMapPan { dx: 0, dy: 1 }],
            "pan-up" => vec![Action::SchemaMapPan { dx: 0, dy: -1 }],
            "step-next" => vec![Action::SchemaMapStep(1)],
            "step-prev" => vec![Action::SchemaMapStep(-1)],
            "edge-prev" => vec![Action::SchemaMapSelectEdge(false)],
            "edge-next" => vec![Action::SchemaMapSelectEdge(true)],
            "zoom-in" => vec![Action::SchemaMapZoom(1)],
            "zoom-out" => vec![Action::SchemaMapZoom(-1)],
            "reset" => vec![Action::SchemaMapReset],
            "fit" => vec![Action::SchemaMapFit],
            "cycle-focus" => vec![Action::SchemaMapCycleFocus],
            "edge-labels" => vec![Action::SchemaMapToggleEdgeLabels],
            "toggle-layout" => vec![Action::SchemaMapToggleLayout],
            "open-tree" => vec![Action::SchemaMapOpenInTree],
            "query" => vec![Action::SchemaMapQuery],
            "filter-start" => vec![Action::SchemaMapFilterStart],
            "refresh" => vec![Action::TreeRefresh],
            _ => return None,
        },
        "output" => match id {
            "filter-start" => vec![Action::NotificationsFilterStart],
            "clear" => vec![Action::NotificationsClear],
            "cancel" => vec![Action::PanelSwitch(pgx_ui::pages::PanelTab::Results)],
            "panel-prev" | "panel-next" => {
                vec![Action::PanelSwitch(pgx_ui::pages::PanelTab::Results)]
            }
            _ => return None,
        },
        "help" => match id {
            "close" => vec![Action::HelpClose],
            "tab-next" => vec![Action::HelpNextTab(false)],
            "tab-prev" => vec![Action::HelpNextTab(true)],
            "search-start" => vec![Action::HelpSearchStart],
            "scroll-down" => vec![Action::HelpScroll(1)],
            "scroll-up" => vec![Action::HelpScroll(-1)],
            "page-down" => {
                let page = state.term_size.1.saturating_sub(2).max(1) as isize;
                let amount = if app_key_matches_char(&key, 'd') {
                    (page / 2).max(1)
                } else {
                    page
                };
                vec![Action::HelpScroll(amount)]
            }
            "page-up" => {
                let page = state.term_size.1.saturating_sub(2).max(1) as isize;
                let amount = if app_key_matches_char(&key, 'u') {
                    (page / 2).max(1)
                } else {
                    page
                };
                vec![Action::HelpScroll(-amount)]
            }
            "top" => vec![Action::HelpGoto(false)],
            "bottom" => vec![Action::HelpGoto(true)],
            other if other.starts_with("tab-") => {
                let index = other
                    .strip_prefix("tab-")?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(1)?;
                vec![Action::HelpTab(pgx_ui::help::HelpTab::ALL[index])]
            }
            _ => return None,
        },
        "pager" => match id {
            "close" => vec![Action::PagerClose],
            "scroll-down" => vec![Action::PagerScroll(1)],
            "scroll-up" => vec![Action::PagerScroll(-1)],
            "page-down" => vec![Action::PagerScroll(10)],
            "page-up" => vec![Action::PagerScroll(-10)],
            "top" => vec![Action::PagerGoto(false)],
            "bottom" => vec![Action::PagerGoto(true)],
            "wrap" => vec![Action::PagerWrap],
            "toggle-regex" => vec![Action::PagerSearchToggleRegex],
            "toggle-case" => vec![Action::PagerSearchToggleCase],
            "search-start" => vec![Action::PagerSearchStart],
            "next-match" => vec![Action::PagerNextMatch(true)],
            "prev-match" => vec![Action::PagerNextMatch(false)],
            _ => return None,
        },
        "picker" => match id {
            "cancel" => vec![Action::PickerCancel],
            "accept" => vec![Action::PickerAccept],
            "backspace" => vec![Action::PickerBackspace],
            "move-down" => vec![Action::PickerMove(true)],
            "move-up" => vec![Action::PickerMove(false)],
            _ => return None,
        },
        "confirm" => match id {
            "accept" => vec![Action::ConfirmDangerous],
            "cancel" => vec![Action::CancelDangerous],
            _ => return None,
        },
        "context-menu" => match id {
            "close" => vec![Action::ContextClose],
            "accept" => vec![Action::ContextAccept],
            "move-down" => vec![Action::ContextMove(true)],
            "move-up" => vec![Action::ContextMove(false)],
            _ => return None,
        },
        "keymap-editor" => match id {
            "cancel" => vec![Action::KeymapEditorCancel],
            "move-down" => vec![Action::KeymapEditorMove(true)],
            "move-up" => vec![Action::KeymapEditorMove(false)],
            "capture-start" => vec![Action::KeymapEditorCaptureStart],
            "clear" => vec![Action::KeymapEditorClear],
            "reset" => vec![Action::KeymapEditorReset],
            _ => return None,
        },
        "snippet-manager" => match id {
            "cancel" => vec![Action::SnippetManagerCancel],
            "move-down" => vec![Action::SnippetManagerMove(true)],
            "move-up" => vec![Action::SnippetManagerMove(false)],
            "new" => vec![Action::SnippetManagerNew],
            "edit" => vec![Action::SnippetManagerEdit],
            "delete" => vec![Action::SnippetManagerDelete],
            _ => return None,
        },
        "snippet-edit" => match id {
            "cancel" => vec![Action::SnippetManagerCancel],
            "field-next" => vec![Action::SnippetManagerField(true)],
            "field-prev" => vec![Action::SnippetManagerField(false)],
            "backspace" => vec![Action::SnippetManagerBackspace],
            "save" => vec![Action::SnippetManagerSave],
            _ => return None,
        },
        "macro-manager" => match id {
            "cancel" => vec![Action::MacroManagerCancel],
            "move-down" => vec![Action::MacroManagerMove(true)],
            "move-up" => vec![Action::MacroManagerMove(false)],
            "record-toggle" => vec![Action::MacroManagerRecordToggle],
            "play" => vec![Action::MacroManagerPlay],
            "delete" => vec![Action::MacroManagerDelete],
            _ => return None,
        },
        "export-dialog" => {
            let field = state.export_dialog.as_ref().map(|dialog| dialog.field);
            match id {
                "field-next" => vec![Action::ExportDialogField(true)],
                "field-prev" => vec![Action::ExportDialogField(false)],
                "up" | "down" if field == Some(2) => {
                    vec![Action::ExportDialogRecent(id == "down")]
                }
                "up" => vec![Action::ExportDialogField(false)],
                "down" => vec![Action::ExportDialogField(true)],
                "value-prev" => vec![Action::ExportDialogValue(false)],
                "value-next" => vec![Action::ExportDialogValue(true)],
                "submit" => vec![Action::ExportDialogSubmit],
                "cancel" => vec![Action::ExportDialogCancel],
                "backspace" => vec![Action::ExportDialogBackspace],
                _ => return None,
            }
        }
        "copy-wizard" => {
            let field = state.copy_wizard.as_ref().map(|wizard| wizard.field);
            match id {
                "field-next" => vec![Action::CopyWizardField(true)],
                "field-prev" => vec![Action::CopyWizardField(false)],
                "left" | "right" if field == Some(0) => vec![Action::CopyWizardCycleDirection],
                "left" | "right" if field == Some(1) => vec![Action::CopyWizardCycleFormat],
                "left" | "right" => return None,
                "submit" => vec![Action::CopyWizardSubmit],
                "cancel" => vec![Action::CopyWizardCancel],
                "backspace" => vec![Action::CopyWizardBackspace],
                _ => return None,
            }
        }
        _ => None?,
    };
    Some(actions)
}

fn app_key_matches_char(key: &KeyEvent, ch: char) -> bool {
    matches!(key.code, KeyCode::Char(c) if c == ch)
}

fn to_edit_key(key: KeyEvent) -> Option<EditKey> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    Some(match key.code {
        KeyCode::Char('h') if ctrl => EditKey::CtrlBackspace,
        KeyCode::Char(ch) if ctrl => EditKey::Ctrl(ch),
        KeyCode::Char(ch) if alt => EditKey::Alt(ch),
        KeyCode::Char(ch) => EditKey::Char(ch),
        KeyCode::Enter => EditKey::Enter,
        KeyCode::Tab => EditKey::Tab,
        KeyCode::Backspace if ctrl => EditKey::CtrlBackspace,
        KeyCode::Backspace => EditKey::Backspace,
        KeyCode::Delete if ctrl => EditKey::CtrlDelete,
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

fn is_double_click(state: &AppState, mouse: MouseEvent) -> bool {
    state.last_click.is_some_and(|(at, x, y)| {
        at.elapsed() < std::time::Duration::from_millis(400) && x == mouse.column && y == mouse.row
    })
}

fn overlay_click_actions(
    mouse: MouseEvent,
    state: &AppState,
    rects: &LayoutRects,
    size: (u16, u16),
) -> Vec<Action> {
    let area = ratatui::layout::Rect::new(0, 0, size.0, size.1);
    let double = is_double_click(state, mouse);
    let col = mouse.column;
    let row = mouse.row;

    if state.help_open {
        // Tabs live in the top border title: " pgx help [Keys] Commands ...".
        if row == area.y {
            let mut x = area.x + " pgx help ".len() as u16;
            for (index, tab) in pgx_ui::help::HelpTab::ALL.iter().enumerate() {
                let label = tab.label();
                let width = label.len() + usize::from(*tab == state.help_tab) * 2;
                if col >= x && col < x + width as u16 {
                    return vec![Action::HelpTabIndex(index)];
                }
                x = x.saturating_add(width as u16 + 1);
            }
        }
        return vec![];
    }

    if state.picker.open {
        let height = 12.min(rects.editor.height);
        let width = 60.min(rects.editor.width.saturating_sub(2));
        let x = rects
            .editor
            .x
            .saturating_add(rects.editor.width.saturating_sub(width));
        let y = rects
            .editor
            .y
            .saturating_add(rects.editor.height.saturating_sub(height.saturating_add(1)));
        let rect = ratatui::layout::Rect {
            x,
            y,
            width,
            height,
        };
        if !in_rect(rect, col, row) {
            return vec![];
        }
        let visible = height.saturating_sub(4) as usize;
        let start = state
            .picker
            .selected
            .saturating_sub(visible.saturating_sub(1));
        let line = row.saturating_sub(rect.y + 1) as usize;
        if line < visible {
            let index = start + line;
            if index < state.picker.matches.len() {
                let accept = double
                    || !matches!(
                        state.picker_mode,
                        crate::action::PickerMode::Themes | crate::action::PickerMode::Designs
                    );
                return vec![Action::PickerClick { index, accept }];
            }
        }
        return vec![];
    }

    if state.snippet_prompt.is_some() {
        if let Some(prompt) = &state.snippet_prompt {
            let rect = pgx_ui::modal::rect_for(area, prompt.names.len(), 64, 14, true);
            if in_rect(rect, col, row) {
                let line = row.saturating_sub(rect.y + 1) as usize;
                if line < prompt.names.len() {
                    return vec![Action::SnippetPromptClick(line)];
                }
            }
        }
        return vec![];
    }

    if let Some(confirm) = &state.pending_confirm {
        let _ = confirm;
        let rect = pgx_ui::modal::rect_for(area, 5, 76, 12, true);
        if in_rect(rect, col, row) && row == rect.bottom().saturating_sub(1) {
            let mid = rect.x + rect.width / 2;
            return vec![if col < mid {
                Action::ConfirmDangerous
            } else {
                Action::CancelDangerous
            }];
        }
        return vec![];
    }

    if let Some(dialog) = &state.export_dialog {
        let recent = if state.recent_export_dirs.is_empty() {
            1
        } else {
            state.recent_export_dirs.len().min(5)
        };
        let lines = 3 + recent;
        let rect = pgx_ui::modal::rect_for(area, lines, 72, 12, true);
        if !in_rect(rect, col, row) {
            return vec![];
        }
        let line = row.saturating_sub(rect.y + 1) as usize;
        let click_row = match line {
            0 => Some(0),
            1 => Some(1),
            n if n >= 3 => Some(2 + (n - 3)),
            _ => None,
        };
        if let Some(click_row) = click_row {
            let _ = dialog;
            let submit = double && line != 0;
            return vec![Action::ExportDialogClick {
                row: click_row,
                submit,
            }];
        }
        return vec![];
    }

    if let Some(wizard) = &state.copy_wizard {
        let lines = 6 + wizard.preview.len().min(8);
        let rect = pgx_ui::modal::rect_for(area, lines, 78, 16, true);
        if in_rect(rect, col, row) {
            let line = row.saturating_sub(rect.y + 1) as usize;
            if line < 5 {
                return vec![Action::CopyWizardClick {
                    row: line,
                    submit: double,
                }];
            }
        }
        return vec![];
    }

    if let Some(manager) = &state.snippet_manager {
        if manager.editing.is_some() {
            let rect = pgx_ui::modal::rect_for(area, 3, 74, 14, true);
            if in_rect(rect, col, row) {
                let line = row.saturating_sub(rect.y + 1) as usize;
                if line < 3 {
                    return vec![Action::SnippetManagerClick {
                        row: line,
                        activate: false,
                    }];
                }
            }
        } else {
            let names = state.snippet_names();
            let lines = names.len().max(1);
            let rect = pgx_ui::modal::rect_for(area, lines, 74, 14, true);
            if in_rect(rect, col, row) && !names.is_empty() {
                let line = row.saturating_sub(rect.y + 1) as usize;
                if line < names.len() {
                    return vec![Action::SnippetManagerClick {
                        row: line,
                        activate: double,
                    }];
                }
            }
        }
        return vec![];
    }

    if let Some(editor) = &state.keymap_editor {
        let entries = state.keymap_entries();
        let start = editor.selected.saturating_sub(6);
        let visible = entries.len().saturating_sub(start).min(12);
        let lines = 1 + usize::from(editor.conflict.is_some()) + visible;
        let rect = pgx_ui::modal::rect_for(area, lines, 78, 18, true);
        if in_rect(rect, col, row) {
            let line = row.saturating_sub(rect.y + 1) as usize;
            let offset = 1 + usize::from(editor.conflict.is_some());
            if line >= offset && line < offset + visible {
                let index = start + (line - offset);
                return vec![Action::KeymapEditorClick {
                    row: index,
                    activate: double,
                }];
            }
        }
        return vec![];
    }

    if state.macro_manager.is_some() {
        let names = state.macro_names();
        let lines = 1 + names.len().max(1);
        let rect = pgx_ui::modal::rect_for(area, lines, 74, 16, true);
        if in_rect(rect, col, row) && !names.is_empty() {
            let line = row.saturating_sub(rect.y + 1) as usize;
            if line >= 1 && line <= names.len() {
                return vec![Action::MacroManagerClick {
                    row: line - 1,
                    activate: double,
                }];
            }
        }
        return vec![];
    }

    vec![]
}

fn layout_ratio(divider: Divider, mouse: MouseEvent, rects: &LayoutRects) -> f32 {
    match divider {
        Divider::Tree => {
            let left = f32::from(rects.tree.x);
            let span = f32::from(rects.main.x + rects.main.width) - left;
            (f32::from(mouse.column) - left) / span.max(1.0)
        }
        Divider::Editor => {
            let top = f32::from(rects.main.y);
            let span = f32::from(rects.main.height);
            (f32::from(mouse.row.saturating_add(1)) - top) / span.max(1.0)
        }
    }
}

fn layout_resize_action(divider: Divider, mouse: MouseEvent, rects: &LayoutRects) -> Action {
    let ratio = layout_ratio(divider, mouse, rects);
    match divider {
        Divider::Tree => Action::ResizeTree(ratio),
        Divider::Editor => Action::ResizeEditor(ratio),
    }
}

fn context_menu_rect(state: &AppState, size: (u16, u16)) -> ratatui::layout::Rect {
    let area = ratatui::layout::Rect::new(0, 0, size.0, size.1);
    let label_width = pgx_ui::context_menu::label_width(&state.context.items);
    let width = (label_width as u16 + 4).min(area.width);
    let height = (state.context.items.len() as u16 + 2).min(area.height);
    let x = state
        .context
        .x
        .clamp(area.x, area.x + area.width.saturating_sub(width));
    let y = state
        .context
        .y
        .clamp(area.y, area.y + area.height.saturating_sub(height));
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
    if let Some(drag) = state.layout_drag {
        return match mouse.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                vec![layout_resize_action(drag, mouse, rects)]
            }
            MouseEventKind::Up(MouseButton::Left) | MouseEventKind::Down(MouseButton::Left) => {
                vec![Action::LayoutDragEnd]
            }
            _ => vec![],
        };
    }
    if matches!(mouse.kind, MouseEventKind::Up(MouseButton::Left)) && state.grid_drag_col.is_some()
    {
        return vec![Action::GridDragEnd];
    }
    if state.page == Page::Sql
        && mouse.kind == MouseEventKind::Drag(MouseButton::Left)
        && let Some(col) = state.grid_drag_col
    {
        if let Some((origin_x, origin_width)) = state.grid_drag_origin {
            let dx = i32::from(mouse.column) - i32::from(origin_x);
            let target = (i32::from(origin_width) + dx).clamp(6, 80);
            let current = state.grid.widths.get(col).copied().unwrap_or(14) as i32;
            let delta = (target - current) as i16;
            if delta != 0 {
                return vec![
                    Action::Focus(Pane::Results),
                    Action::GridResize { col, delta },
                ];
            }
        }
        return vec![];
    }
    // Modal overlays absorb mouse input so background panes/page do not
    // change underneath them; wheel scrolling still works inside help,
    // pager and picker overlays.
    if matches!(
        mouse.kind,
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
    ) {
        let down = mouse.kind == MouseEventKind::ScrollDown;
        let delta = if down { 3 } else { -3 };
        if state.help_open {
            return vec![Action::HelpScroll(delta)];
        }
        if state.pager.open {
            return vec![Action::PagerScroll(delta)];
        }
        if state.picker.open {
            return vec![Action::PickerMove(down)];
        }
        if state.snippet_manager.is_some() {
            return vec![Action::SnippetManagerMove(down)];
        }
        if state.keymap_editor.is_some() {
            return vec![Action::KeymapEditorMove(down)];
        }
        if state.macro_manager.is_some() {
            return vec![Action::MacroManagerMove(down)];
        }
        if state.export_dialog.is_some() {
            return vec![Action::ExportDialogRecent(down)];
        }
    }
    if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
        let actions = overlay_click_actions(mouse, state, rects, size);
        if !actions.is_empty() {
            return actions;
        }
    }
    if state.help_open
        || state.pager.open
        || state.picker.open
        || state.snippet_prompt.is_some()
        || state.pending_confirm.is_some()
        || state.export_dialog.is_some()
        || state.copy_wizard.is_some()
        || state.snippet_manager.is_some()
        || state.keymap_editor.is_some()
        || state.macro_manager.is_some()
    {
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
    let editor_border_y = rects.panel_tabs.y.saturating_sub(1).max(rects.editor.y);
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
    if matches!(
        mouse.kind,
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
    ) && state.page == Page::Connections
        && state.conn_form.is_none()
        && (in_rect(rects.tree, mouse.column, mouse.row)
            || in_rect(rects.main, mouse.column, mouse.row))
    {
        return vec![Action::ConnMove(mouse.kind == MouseEventKind::ScrollDown)];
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
            if let Some((set, row, col)) = grid_pointer_at(state, rects, mouse.column, mouse.row) {
                actions.insert(1, pointer_action(set, row, col, state.result_index));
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
                    layout_ratio(Divider::Tree, mouse, rects)
                };
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    vec![
                        Action::LayoutDragStart(Divider::Tree),
                        Action::ResizeTree(width),
                    ]
                } else {
                    vec![Action::ResizeTree(width)]
                }
            } else if mouse.row.abs_diff(editor_border_y) <= 1
                && mouse.column >= rects.main.x
                && mouse.column < rects.main.x + rects.main.width
            {
                let width = if mouse.kind == MouseEventKind::Down(MouseButton::Left) && double {
                    0.50
                } else {
                    layout_ratio(Divider::Editor, mouse, rects)
                };
                if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                    vec![
                        Action::LayoutDragStart(Divider::Editor),
                        Action::ResizeEditor(width),
                    ]
                } else {
                    vec![Action::ResizeEditor(width)]
                }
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
                    && state
                        .grid
                        .border_at_point(rects.results, mouse.column, mouse.row)
                        .is_some()
                {
                    vec![Action::Focus(Pane::Results)]
                } else if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && mouse.column > rects.results.x
                    && let Some(col) =
                        state
                            .grid
                            .border_at_point(rects.results, mouse.column, mouse.row)
                {
                    let mut actions = vec![
                        Action::Focus(Pane::Results),
                        Action::GridDragStart(col),
                        Action::GridPointer {
                            row: state.grid.row,
                            col,
                        },
                    ];
                    if double {
                        actions.push(Action::GridAutoFitColumn(col));
                    }
                    actions.push(Action::GridDragAnchor(mouse.column));
                    actions
                } else if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && let Some(col) =
                        state
                            .grid
                            .header_at_point(rects.results, mouse.column, mouse.row)
                {
                    vec![Action::Focus(Pane::Results), Action::GridSortColumn(col)]
                } else if let Some((set, row, col)) =
                    grid_pointer_at(state, rects, mouse.column, mouse.row)
                {
                    let mut actions = vec![
                        Action::Focus(Pane::Results),
                        pointer_action(set, row, col, state.result_index),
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
                let inner = ratatui::layout::Rect {
                    x: rects.tree.x.saturating_add(1),
                    y: rects.tree.y.saturating_add(1),
                    width: rects.tree.width.saturating_sub(2),
                    height: rects.tree.height.saturating_sub(2),
                };
                if in_rect(inner, mouse.column, mouse.row) {
                    let index = (mouse.row.saturating_sub(inner.y)) as usize + state.tree.top;
                    vec![Action::Focus(Pane::Tree), Action::TreePointer { index }]
                } else {
                    vec![Action::Focus(Pane::Tree)]
                }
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
            if state.results.len() > 1 || state.grid.inspecting || state.grid.expanded {
                vec![Action::GridScroll(-1)]
            } else {
                vec![Action::GridViewportScroll(-1)]
            }
        }
        MouseEventKind::ScrollUp
            if state.page == Page::Sql
                && state.panel_tab == pgx_ui::pages::PanelTab::Output
                && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            vec![Action::NotificationsScroll(-3)]
        }
        MouseEventKind::ScrollDown
            if state.page == Page::Sql
                && state.panel_tab == pgx_ui::pages::PanelTab::Output
                && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            vec![Action::NotificationsScroll(3)]
        }
        MouseEventKind::ScrollDown
            if state.page == Page::Sql && in_rect(rects.results, mouse.column, mouse.row) =>
        {
            if state.results.len() > 1 || state.grid.inspecting || state.grid.expanded {
                vec![Action::GridScroll(1)]
            } else {
                vec![Action::GridViewportScroll(1)]
            }
        }
        MouseEventKind::ScrollUp
            if state.page == Page::Sql && in_rect(rects.tree, mouse.column, mouse.row) =>
        {
            vec![Action::TreeViewportScroll(-1)]
        }
        MouseEventKind::ScrollDown
            if state.page == Page::Sql && in_rect(rects.tree, mouse.column, mouse.row) =>
        {
            vec![Action::TreeViewportScroll(1)]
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

fn grid_pointer_at(
    state: &AppState,
    rects: &LayoutRects,
    column: u16,
    row: u16,
) -> Option<(usize, usize, usize)> {
    if state.grid.expanded || state.grid.inspecting {
        return None;
    }
    if state.results.len() > 1 && !state.grid.detail_mode {
        pgx_ui::results::combined_cell_at_point(
            &state.results,
            state.result_index,
            &state.grid,
            rects.results,
            column,
            row,
        )
    } else {
        let set = state.active_set()?;
        state
            .grid
            .cell_at_point_in_set(set, rects.results, column, row)
            .map(|(row, col)| (state.result_index, row, col))
    }
}

fn pointer_action(set: usize, row: usize, col: usize, active: usize) -> Action {
    if set == active {
        Action::GridPointer { row, col }
    } else {
        Action::GridSetPointer { set, row, col }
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
        Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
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
        let mut state = AppState::default();
        let mut set = pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO);
        set.columns = vec!["a".into(), "b".into()];
        set.rows = vec![
            vec![Some("1".into()), Some("2".into())],
            vec![Some("3".into()), Some("4".into())],
        ];
        state.results.push(set);
        state.grid.widths = vec![10, 10];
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
    fn ctrl_backspace_and_delete_map_to_word_commands() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.editor.set_mode(pgx_edit::mode::Mode::Insert);
        for (code, modifiers) in [
            (KeyCode::Backspace, KeyModifiers::CONTROL),
            (KeyCode::Char('h'), KeyModifiers::CONTROL),
        ] {
            let actions = from_event(key(code, modifiers), &state, &rects, (100, 40));
            assert!(matches!(
                actions.as_slice(),
                [Action::EditorKey(pgx_edit::keymap::Key::CtrlBackspace)]
            ));
        }
        let actions = from_event(
            key(KeyCode::Delete, KeyModifiers::CONTROL),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions.as_slice(),
            [Action::EditorKey(pgx_edit::keymap::Key::CtrlDelete)]
        ));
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
    #[allow(clippy::field_reassign_with_default)]
    fn modal_dialog_keys_route_to_actions() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.pending_confirm = Some(crate::action::RunRequest {
            sql: "drop table x".into(),
            start: 0,
        });
        assert!(matches!(
            from_event(
                key(KeyCode::Char('y'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::ConfirmDangerous
        ));
        assert!(matches!(
            from_event(
                key(KeyCode::Esc, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::CancelDangerous
        ));
        state.pending_confirm = None;

        let mut set = pgx_db::result::ResultSet::new("select id".into(), std::time::Duration::ZERO);
        set.columns = vec!["id".into()];
        set.rows = vec![vec![Some("1".into())]];
        state.results = vec![set];
        state.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
        assert!(state.export_dialog.is_some());
        assert!(matches!(
            from_event(
                key(KeyCode::Enter, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::ExportDialogSubmit
        ));
        assert!(matches!(
            from_event(
                key(KeyCode::Char('x'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::ExportDialogChar('x')
        ));
        state.reduce(Action::ExportDialogCancel);

        state.reduce(Action::CopyWizardOpen);
        assert!(matches!(
            from_event(
                key(KeyCode::Char('e'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::CopyWizardCycleDirection
        ));
        assert!(matches!(
            from_event(
                key(KeyCode::Enter, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::CopyWizardSubmit
        ));
        state.reduce(Action::CopyWizardCancel);

        state.reduce(Action::SnippetManagerOpen);
        assert!(matches!(
            from_event(
                key(KeyCode::Char('n'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::SnippetManagerNew
        ));
        state.reduce(Action::SnippetManagerCancel);

        state.reduce(Action::KeymapEditorOpen);
        assert!(matches!(
            from_event(
                key(KeyCode::Enter, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::KeymapEditorCaptureStart
        ));
        state.keymap_editor.as_mut().unwrap().capturing = true;
        assert!(matches!(
            from_event(
                key(KeyCode::Char('z'), KeyModifiers::CONTROL),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Ctrl('z'))
        ));
        state.reduce(Action::KeymapEditorCancel);

        state.reduce(Action::MacroManagerOpen);
        assert!(matches!(
            from_event(
                key(KeyCode::Enter, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::MacroManagerPlay
        ));
        state.reduce(Action::MacroManagerCancel);

        state.connecting = true;
        assert!(matches!(
            from_event(
                key(KeyCode::Esc, KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::CancelConnect
        ));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn pager_connection_result_keys_report_new_actions() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.pager.open = true;
        assert!(matches!(
            from_event(
                key(KeyCode::Char('r'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::PagerSearchToggleRegex
        ));
        assert!(matches!(
            from_event(
                key(KeyCode::Char('a'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::PagerSearchToggleCase
        ));
        state.pager.close();

        state.reduce(Action::PageSwitch(pgx_ui::pages::Page::Connections));
        for (ch, check) in [('D', 0usize), ('R', 1usize), ('t', 2usize), ('y', 3usize)] {
            let actions = from_event(
                key(KeyCode::Char(ch), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40),
            );
            assert!(
                matches!(
                    (&actions[0], check),
                    (Action::ConnDuplicate, 0)
                        | (Action::ConnRename, 1)
                        | (Action::ConnTest, 2)
                        | (Action::ConnCopyHandle, 3)
                ),
                "key {ch} mapped to {:?}",
                actions
            );
        }
        state.reduce(Action::PageSwitch(pgx_ui::pages::Page::Sql));
        state.reduce(Action::Focus(pgx_ui::layout::Pane::Results));
        assert!(matches!(
            from_event(
                key(KeyCode::Char('S'), KeyModifiers::NONE),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::GridSortReset
        ));
        state.copy_running = true;
        assert!(matches!(
            from_event(
                key(KeyCode::Char('c'), KeyModifiers::CONTROL),
                &state,
                &rects,
                (100, 40)
            )[0],
            Action::CancelCopy
        ));
    }

    #[test]
    fn space_q_switches_to_query_page_and_editor() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState {
            page: pgx_ui::pages::Page::History,
            focus: pgx_ui::layout::Pane::Results,
            space_prefix: true,
            ..AppState::default()
        };
        let actions = from_event(
            key(KeyCode::Char('q'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::SpacePrefix));
        assert!(matches!(
            actions[1],
            Action::PageSwitch(pgx_ui::pages::Page::Sql)
        ));
        assert!(matches!(
            actions[2],
            Action::Focus(pgx_ui::layout::Pane::Editor)
        ));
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

    #[test]
    fn grid_column_drag_tracks_pointer_origin() {
        let size = (100, 40);
        let mut state = AppState::default();
        let mut set = pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO);
        set.columns = vec!["a".into(), "b".into()];
        set.rows = vec![vec![Some("1".into()), Some("2".into())]];
        state.results.push(set);
        state.grid.widths = vec![14, 14];
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let border_x = rects.results.x + 15;
        let border_y = rects.results.y + 1;
        assert_eq!(
            state
                .grid
                .border_at_point(rects.results, border_x, border_y),
            Some(0)
        );
        let mouse = |kind, column, row| {
            Event::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            })
        };
        for action in from_event(
            mouse(MouseEventKind::Down(MouseButton::Left), border_x, border_y),
            &state,
            &rects,
            size,
        ) {
            state.reduce(action);
        }
        assert_eq!(state.grid_drag_origin, Some((border_x, 14)));
        let actions = from_event(
            mouse(
                MouseEventKind::Drag(MouseButton::Left),
                border_x + 4,
                border_y,
            ),
            &state,
            &rects,
            size,
        );
        assert!(matches!(
            actions[1],
            Action::GridResize { col: 0, delta: 4 }
        ));
        for action in actions {
            state.reduce(action);
        }
        assert_eq!(state.grid.widths[0], 18);
        // A drag event only applies the offset from the original pointer
        // position, not one more pixel per event.
        let actions = from_event(
            mouse(
                MouseEventKind::Drag(MouseButton::Left),
                border_x + 2,
                border_y,
            ),
            &state,
            &rects,
            size,
        );
        assert!(matches!(
            actions[1],
            Action::GridResize { col: 0, delta: -2 }
        ));
        for action in actions {
            state.reduce(action);
        }
        assert_eq!(state.grid.widths[0], 16);
        let actions = from_event(
            mouse(
                MouseEventKind::Up(MouseButton::Left),
                border_x + 2,
                border_y,
            ),
            &state,
            &rects,
            size,
        );
        assert!(matches!(actions[0], Action::GridDragEnd));
        for action in actions {
            state.reduce(action);
        }
        assert!(state.grid_drag_col.is_none());
        assert!(state.grid_drag_origin.is_none());
    }

    #[test]
    fn context_menu_rect_uses_display_width_and_clamps() {
        let mut state = AppState::default();
        state.context.show(
            98,
            38,
            vec![pgx_ui::context_menu::Item {
                id: "copy-cell",
                label: "复制 漢字",
            }],
        );
        let rect = super::context_menu_rect(&state, (100, 40));
        assert_eq!(rect.width, 13);
        assert_eq!(rect.x, 87);
        assert_eq!(rect.y, 37);
    }

    #[test]
    fn tree_border_click_only_focuses_without_moving_selection() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let state = AppState::default();
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: rects.tree.x,
                row: rects.tree.y + 2,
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
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, Action::TreePointer { .. }))
        );
    }

    #[test]
    fn connections_page_wheel_moves_saved_connection_selection() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::PageSwitch(pgx_ui::pages::Page::Connections));
        let actions = from_event(
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: rects.tree.x + 2,
                row: rects.tree.y + 2,
                modifiers: KeyModifiers::NONE,
            }),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::ConnMove(true)));
    }

    #[test]
    fn tree_divider_drag_stays_glued_when_pointer_jumps() {
        use pgx_ui::layout::Divider;
        let size = (100, 40);
        let mut state = AppState::default();
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let border_x = rects.tree.x + rects.tree.width;
        let mid_y = rects.main.y + 4;
        let mouse = |kind, column, row| {
            Event::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            })
        };
        for action in from_event(
            mouse(MouseEventKind::Down(MouseButton::Left), border_x, mid_y),
            &state,
            &rects,
            size,
        ) {
            state.reduce(action);
        }
        assert_eq!(state.layout_drag, Some(Divider::Tree));

        let rects = compute(Rect::new(0, 0, 100, 40), &state.layout);
        let target_x = 42;
        let actions = from_event(
            mouse(MouseEventKind::Drag(MouseButton::Left), target_x, mid_y),
            &state,
            &rects,
            size,
        );
        assert!(matches!(actions[0], Action::ResizeTree(_)));
        state.reduce(actions[0].clone());
        assert!(
            (state.layout.tree_width - 0.42).abs() < 0.001,
            "tree_width={}",
            state.layout.tree_width
        );

        let actions = from_event(
            mouse(MouseEventKind::Up(MouseButton::Left), target_x, mid_y),
            &state,
            &rects,
            size,
        );
        assert!(matches!(actions[0], Action::LayoutDragEnd));
        state.reduce(actions[0].clone());
        assert!(state.layout_drag.is_none());
    }

    #[test]
    fn editor_divider_drag_moves_stacked_split_by_row() {
        use pgx_ui::layout::Divider;
        let size = (100, 40);
        let mut state = AppState::default();
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let divider_y = rects.panel_tabs.y.saturating_sub(1);
        let x = rects.main.x + 4;
        let mouse = |kind, column, row| {
            Event::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            })
        };
        for action in from_event(
            mouse(MouseEventKind::Down(MouseButton::Left), x, divider_y),
            &state,
            &rects,
            size,
        ) {
            state.reduce(action);
        }
        assert_eq!(state.layout_drag, Some(Divider::Editor));
        assert!(state.layout.editor_height < 0.60);

        // A fast jump far from the old border still resizes.
        let rects = compute(Rect::new(0, 0, 100, 40), &state.layout);
        let target_y = rects.main.y + 25;
        let actions = from_event(
            mouse(MouseEventKind::Drag(MouseButton::Left), x, target_y),
            &state,
            &rects,
            size,
        );
        assert!(matches!(actions[0], Action::ResizeEditor(_)));
        state.reduce(actions[0].clone());
        let rects = compute(Rect::new(0, 0, 100, 40), &state.layout);
        assert_eq!(rects.panel_tabs.y, target_y + 1);

        let actions = from_event(
            mouse(MouseEventKind::Up(MouseButton::Left), x, target_y),
            &state,
            &rects,
            size,
        );
        assert!(matches!(actions[0], Action::LayoutDragEnd));
        state.reduce(actions[0].clone());
        assert!(state.layout_drag.is_none());
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn ctrl_c_cancels_modals_instead_of_quitting() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        let ctrl_c = |state: &AppState| {
            from_event(
                key(KeyCode::Char('c'), KeyModifiers::CONTROL),
                state,
                &rects,
                (100, 40),
            )
        };

        state.pending_confirm = Some(crate::action::RunRequest {
            sql: "drop table x".into(),
            start: 0,
        });
        assert!(matches!(ctrl_c(&state)[0], Action::CancelDangerous));
        state.pending_confirm = None;

        let mut set = pgx_db::result::ResultSet::new("select id".into(), std::time::Duration::ZERO);
        set.columns = vec!["id".into()];
        set.rows = vec![vec![Some("1".into())]];
        state.results = vec![set];
        state.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
        assert!(matches!(ctrl_c(&state)[0], Action::ExportDialogCancel));
        state.reduce(Action::ExportDialogCancel);

        state.reduce(Action::CopyWizardOpen);
        assert!(matches!(ctrl_c(&state)[0], Action::CopyWizardCancel));
        state.reduce(Action::CopyWizardCancel);

        state.reduce(Action::SnippetManagerOpen);
        assert!(matches!(ctrl_c(&state)[0], Action::SnippetManagerCancel));
        state.reduce(Action::SnippetManagerCancel);

        state.reduce(Action::KeymapEditorOpen);
        assert!(matches!(ctrl_c(&state)[0], Action::KeymapEditorCancel));
        state.keymap_editor.as_mut().unwrap().capturing = true;
        assert!(matches!(ctrl_c(&state)[0], Action::KeymapEditorCancel));
        state.reduce(Action::KeymapEditorCancel);

        state.reduce(Action::MacroManagerOpen);
        assert!(matches!(ctrl_c(&state)[0], Action::MacroManagerCancel));
        state.reduce(Action::MacroManagerCancel);

        state.reduce(Action::HelpOpen);
        assert!(matches!(ctrl_c(&state)[0], Action::HelpClose));
        state.reduce(Action::HelpClose);

        state.pager.open = true;
        assert!(matches!(ctrl_c(&state)[0], Action::PagerClose));
        state.pager.searching = true;
        assert!(matches!(ctrl_c(&state)[0], Action::PagerSearchCancel));
        state.pager.close();

        state.reduce(Action::PickerOpenCommands);
        assert!(state.picker.open);
        assert!(matches!(ctrl_c(&state)[0], Action::PickerCancel));
        state.reduce(Action::PickerCancel);

        state.reduce(Action::SchemaMapOpen);
        assert!(matches!(ctrl_c(&state)[0], Action::SchemaMapClose));
        assert!(!matches!(ctrl_c(&state)[0], Action::Quit));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn overlays_block_background_keys_and_paste() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::SchemaMapOpen);
        state.reduce(Action::HelpOpen);
        let actions = from_event(
            key(KeyCode::Char('j'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::HelpScroll(1)));
        state.connecting = true;
        let actions = from_event(
            key(KeyCode::Esc, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::HelpClose));
        state.connecting = false;
        state.reduce(Action::HelpClose);
        state.reduce(Action::SchemaMapClose);

        state.reduce(Action::PageSwitch(pgx_ui::pages::Page::Sql));
        let mut set = pgx_db::result::ResultSet::new("select id".into(), std::time::Duration::ZERO);
        set.columns = vec!["id".into()];
        set.rows = vec![vec![Some("1".into())]];
        state.results = vec![set];
        state.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
        assert!(state.export_dialog.is_some());
        state.export_dialog.as_mut().unwrap().field = 1;
        let actions = from_event(Event::Paste("secret\n".into()), &state, &rects, (100, 40));
        assert_eq!(actions.len(), "secret".len());
        assert!(
            actions
                .iter()
                .all(|action| matches!(action, Action::ExportDialogChar(_)))
        );
        for action in actions {
            state.reduce(action);
        }
        assert!(
            state
                .export_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.path.ends_with("secret"))
        );
        state.reduce(Action::ExportDialogCancel);

        state.reduce(Action::PanelSwitch(pgx_ui::pages::PanelTab::Output));
        let actions = from_event(
            key(KeyCode::Char('?'), KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::HelpOpen));
        let actions = from_event(
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::Quit));

        state.reduce(Action::PanelSwitch(pgx_ui::pages::PanelTab::Results));
        state.focus = pgx_ui::layout::Pane::Results;
        state.running = true;
        let actions = from_event(
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::CancelQuery));
    }

    #[test]
    fn prompt_keys_follow_global_keymap_overrides() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        state
            .keymap_overrides
            .insert("command.submit".into(), vec!["ctrl:s".into()]);
        state.rebuild_keymap();
        let actions = from_event(
            key(KeyCode::Char('s'), KeyModifiers::CONTROL),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::CommandSubmit));
        let actions = from_event(
            key(KeyCode::Enter, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(!matches!(actions[0], Action::CommandSubmit));
    }

    #[test]
    fn page_override_uses_action_id_not_original_digit() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state
            .keymap_overrides
            .insert("global.page-1".into(), vec!["alt:h".into()]);
        state.rebuild_keymap();
        let actions = from_event(
            key(KeyCode::Char('h'), KeyModifiers::ALT),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::PageSwitch(page) if page == pgx_ui::pages::Page::ALL[0]
        ));
        let actions = from_event(
            key(KeyCode::Char('1'), KeyModifiers::ALT),
            &state,
            &rects,
            (100, 40),
        );
        assert!(!matches!(actions[0], Action::PageSwitch(_)));
    }

    #[test]
    fn grid_override_accepts_ctrl_and_alt_chords() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState {
            focus: pgx_ui::layout::Pane::Results,
            ..Default::default()
        };
        state
            .keymap_overrides
            .insert("grid.move-down".into(), vec!["ctrl:d".into()]);
        state.rebuild_keymap();
        let actions = from_event(
            key(KeyCode::Char('d'), KeyModifiers::CONTROL),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(actions[0], Action::GridMove { drow: 1, dcol: 0 }));
    }

    #[test]
    fn keymap_editor_captures_extended_keys() {
        let rects = compute(Rect::new(0, 0, 100, 40), &LayoutState::default());
        let mut state = AppState::default();
        state.reduce(Action::KeymapEditorOpen);
        state.keymap_editor.as_mut().unwrap().capturing = true;
        let actions = from_event(
            key(KeyCode::PageUp, KeyModifiers::NONE),
            &state,
            &rects,
            (100, 40),
        );
        assert!(matches!(
            actions[0],
            Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::PageUp)
        ));
    }

    #[test]
    fn filtered_grid_scroll_follows_visible_rows() {
        let mut state = AppState {
            focus: pgx_ui::layout::Pane::Results,
            ..Default::default()
        };
        let mut set =
            pgx_db::result::ResultSet::new("select name".into(), std::time::Duration::ZERO);
        set.columns = vec!["name".into()];
        set.rows = vec![
            vec![Some("alpha".into())],
            vec![Some("beta".into())],
            vec![Some("alpine".into())],
            vec![Some("gamma".into())],
        ];
        state.results = vec![set];
        state.grid.widths = vec![14];
        state.grid.filter_only = true;
        state.grid.query = "alp".into();
        state.grid.row = 0;
        state.reduce(Action::GridScroll(1));
        assert_eq!(state.grid.row, 2);
        state.reduce(Action::GridScroll(-1));
        assert_eq!(state.grid.row, 0);
    }
}
