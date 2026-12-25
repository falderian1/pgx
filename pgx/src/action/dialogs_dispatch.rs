use super::*;

impl AppState {
    pub(super) fn reduce_dialogs_dispatch(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::ConnMove(down) => {
                if self.conn_form.is_none() {
                    self.clamp_conn();
                    let len = self.connections.len();
                    if len > 0 {
                        self.conn_selected = if down {
                            (self.conn_selected + 1).min(len - 1)
                        } else {
                            self.conn_selected.saturating_sub(1)
                        };
                    }
                    self.conn_confirm_delete = false;
                }
                self.dirty = true;
                None
            }
            Action::ConnSelect(index) => {
                if self.conn_form.is_none() {
                    self.conn_selected = index;
                    self.clamp_conn();
                    self.conn_confirm_delete = false;
                }
                self.dirty = true;
                None
            }
            Action::ConnConnect => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    self.last_connection = Some(entry.name.clone());
                    self.pending_connect_saved = Some(entry.clone());
                    self.status_message = format!("connecting {}", entry.name);
                    self.persist_settings();
                } else {
                    self.status_message = "no saved connection — n to create".into();
                }
                self.dirty = true;
                None
            }
            Action::ConnNew => {
                self.conn_form = Some(ConnectionForm::blank());
                self.conn_confirm_delete = false;
                self.focus = Pane::Results;
                self.dirty = true;
                None
            }
            Action::ConnEdit => {
                self.clamp_conn();
                match self.connections.entries().get(self.conn_selected) {
                    Some(entry) => {
                        self.conn_form = Some(ConnectionForm::from_saved(entry));
                        self.focus = Pane::Results;
                    }
                    None => {
                        self.status_message = "no saved connection — n to create".into();
                    }
                }
                self.dirty = true;
                None
            }
            Action::ConnDelete => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected) {
                    if self.conn_confirm_delete {
                        let name = entry.name.clone();
                        self.connections.remove(&name);
                        match self.persist_connections() {
                            Ok(()) => self.status_message = format!("deleted {name}"),
                            Err(error) => {
                                self.status_message =
                                    format!("delete saved but write failed: {error}")
                            }
                        }
                        self.conn_confirm_delete = false;
                        self.clamp_conn();
                    } else {
                        self.conn_confirm_delete = true;
                        self.status_message = format!("press d again to delete {}", entry.name);
                    }
                }
                self.dirty = true;
                None
            }
            Action::ConnDuplicate => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    let base = entry.name.clone();
                    let mut index = 2;
                    let mut name = format!("{base}-{index}");
                    while self.connections.get(&name).is_some() {
                        index += 1;
                        name = format!("{base}-{index}");
                    }
                    let mut copy = entry;
                    copy.name = name.clone();
                    self.connections.upsert(copy);
                    if let Some(position) = self
                        .connections
                        .entries()
                        .iter()
                        .position(|candidate| candidate.name == name)
                    {
                        self.conn_selected = position;
                    }
                    self.status_message = match self.persist_connections() {
                        Ok(()) => format!("duplicated as {name}"),
                        Err(error) => format!("save failed: {error}"),
                    };
                } else {
                    self.status_message = "no saved connection".into();
                }
                self.dirty = true;
                None
            }
            Action::ConnRename => {
                self.clamp_conn();
                let selected = self
                    .connections
                    .entries()
                    .get(self.conn_selected)
                    .map(|entry| entry.name.clone());
                match selected {
                    Some(name) => {
                        self.mode = Mode::Command;
                        self.command = "conn rename ".into();
                        self.status_message = format!("rename {name}: type new name · Enter save");
                    }
                    None => self.status_message = "no saved connection".into(),
                }
                self.dirty = true;
                None
            }
            Action::ConnTest => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    self.status_message = format!("testing {}", entry.name);
                    self.pending_conn_test = Some(entry);
                } else {
                    self.status_message = "no saved connection to test".into();
                }
                self.dirty = true;
                None
            }
            Action::ConnCopyHandle => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    self.copy_out(entry.handle(), "copied connection handle");
                } else {
                    self.status_message = "no saved connection".into();
                }
                self.dirty = true;
                None
            }
            Action::ConnFormMove(down) => {
                if let Some(form) = self.conn_form.as_mut() {
                    form.typing = false;
                    form.move_field(down);
                }
                self.dirty = true;
                None
            }
            Action::ConnFormSelect(index) => {
                if let Some(form) = self.conn_form.as_mut() {
                    form.selected = index.min(CONN_SAVE_ROW);
                    form.typing = false;
                }
                self.dirty = true;
                None
            }
            Action::ConnFormStartTyping => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.selected < CONN_SAVE_ROW
                {
                    form.typing = true;
                }
                self.dirty = true;
                None
            }
            Action::ConnFormStopTyping => {
                if let Some(form) = self.conn_form.as_mut() {
                    form.typing = false;
                    if form.selected == CONN_URL && !form.values[CONN_URL].trim().is_empty() {
                        match form.apply_url() {
                            Ok(()) => {
                                form.selected = CONN_NAME;
                                self.status_message =
                                    "filled fields from url — review and save".into();
                            }
                            Err(message) => self.status_message = message,
                        }
                    }
                }
                self.dirty = true;
                None
            }
            Action::ConnFormChar(ch) => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.typing
                    && form.selected < CONN_SAVE_ROW
                {
                    form.values[form.selected].push(ch);
                }
                self.dirty = true;
                None
            }
            Action::ConnFormText(text) => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.typing
                    && form.selected < CONN_SAVE_ROW
                {
                    let clean: String =
                        text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
                    form.values[form.selected].push_str(clean.trim());
                }
                self.dirty = true;
                None
            }
            Action::ConnFormBackspace => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.typing
                    && form.selected < CONN_SAVE_ROW
                {
                    form.values[form.selected].pop();
                }
                self.dirty = true;
                None
            }
            Action::ConnFormCancel => {
                if self.conn_form.take().is_some() {
                    self.status_message = "cancelled".into();
                    self.focus = Pane::Tree;
                }
                self.dirty = true;
                None
            }
            Action::ConnFormSave => {
                if let Some(form) = self.conn_form.clone() {
                    match form.to_saved() {
                        Ok(entry) => {
                            if let Some(old) = &form.editing
                                && old != &entry.name
                            {
                                self.connections.remove(old);
                            }
                            self.connections.upsert(entry.clone());
                            match self.persist_connections() {
                                Ok(()) => {
                                    self.conn_form = None;
                                    if let Some(index) = self
                                        .connections
                                        .entries()
                                        .iter()
                                        .position(|e| e.name == entry.name)
                                    {
                                        self.conn_selected = index;
                                    }
                                    self.focus = Pane::Tree;
                                    self.status_message = format!("saved {} (0600)", entry.name);
                                }
                                Err(error) => {
                                    self.status_message =
                                        format!("save failed: {error} — form kept, Esc to cancel");
                                }
                            }
                        }
                        Err(message) => self.status_message = message,
                    }
                }
                self.dirty = true;
                None
            }
            Action::ReplaceBuffer(text) => {
                self.editor = EditorState::new(&text);
                self.sync_active_tab();
                self.completion.close();
                self.status_message = "buffer edited".into();
                self.dirty = true;
                None
            }
            Action::ConfirmDangerous => {
                if let Some(request) = self.pending_confirm.take() {
                    self.launch_request(request);
                }
                self.dirty = true;
                None
            }
            Action::CancelDangerous => {
                if self.pending_confirm.take().is_some() {
                    self.status_message = "cancelled".into();
                    self.dirty = true;
                }
                None
            }
            Action::CancelConnect => {
                if self.connecting {
                    self.pending_cancel_connect = true;
                    self.status_message = "cancelling connect".into();
                    self.dirty = true;
                } else {
                    self.status_message = "not connecting".into();
                    self.dirty = true;
                }
                None
            }
            Action::ExportDialogOpen(format) => {
                self.open_export_dialog(format);
                self.dirty = true;
                None
            }
            Action::ExportDialogField(down) => {
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.field = if down {
                        (dialog.field + 1) % 3
                    } else {
                        (dialog.field + 2) % 3
                    };
                }
                self.dirty = true;
                None
            }
            Action::ExportDialogValue(forward) => {
                if let Some(dialog) = self.export_dialog.as_mut() {
                    match dialog.field {
                        0 => {
                            let formats = [
                                pgx_db::export::Format::Csv,
                                pgx_db::export::Format::Tsv,
                                pgx_db::export::Format::Json,
                                pgx_db::export::Format::Markdown,
                                pgx_db::export::Format::Sql,
                            ];
                            let index = formats
                                .iter()
                                .position(|format| *format == dialog.format)
                                .unwrap_or(0);
                            let next = if forward {
                                (index + 1) % formats.len()
                            } else {
                                (index + formats.len() - 1) % formats.len()
                            };
                            dialog.format = formats[next];
                            if let Some(path) = dialog.path.rsplit_once('.').map(|(stem, _)| stem) {
                                dialog.path = format!("{path}.{}", dialog.format.extension());
                            }
                        }
                        2 => {
                            let count = self.recent_export_dirs.len();
                            if count > 0 {
                                dialog.recent_selected = if forward {
                                    (dialog.recent_selected + 1).min(count - 1)
                                } else {
                                    dialog.recent_selected.saturating_sub(1)
                                };
                            }
                        }
                        _ => {}
                    }
                }
                self.dirty = true;
                None
            }
            Action::ExportDialogChar(ch) => {
                if let Some(dialog) = self.export_dialog.as_mut()
                    && dialog.field == 1
                    && !ch.is_control()
                {
                    dialog.path.push(ch);
                }
                self.dirty = true;
                None
            }
            Action::ExportDialogBackspace => {
                if let Some(dialog) = self.export_dialog.as_mut()
                    && dialog.field == 1
                {
                    dialog.path.pop();
                }
                self.dirty = true;
                None
            }
            Action::ExportDialogRecent(down) => {
                let count = self.recent_export_dirs.len();
                let Some(dialog) = self.export_dialog.as_mut() else {
                    self.dirty = true;
                    return None;
                };
                if count == 0 {
                    self.dirty = true;
                    return None;
                }
                dialog.recent_selected = if down {
                    (dialog.recent_selected + 1).min(count - 1)
                } else {
                    dialog.recent_selected.saturating_sub(1)
                };
                if let Some(dir) = self.recent_export_dirs.get(dialog.recent_selected) {
                    let filename = std::path::Path::new(&dialog.path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("export.{}", dialog.format.extension()));
                    dialog.path = format!("{}/{filename}", dir.trim_end_matches('/'));
                }
                self.dirty = true;
                None
            }
            Action::ExportDialogClick { row, submit } => {
                let mut activate = submit;
                if let Some(dialog) = self.export_dialog.as_mut() {
                    match row {
                        0 => dialog.field = 0,
                        1 => dialog.field = 1,
                        n => {
                            let len = self.recent_export_dirs.len();
                            let offset = n - 2;
                            if len > 0 && offset < len.min(5) {
                                let actual = len - 1 - offset;
                                dialog.field = 2;
                                dialog.recent_selected = actual;
                                if let Some(dir) = self.recent_export_dirs.get(actual) {
                                    let filename = std::path::Path::new(&dialog.path)
                                        .file_name()
                                        .and_then(|name| name.to_str())
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| {
                                            format!("export.{}", dialog.format.extension())
                                        });
                                    dialog.path =
                                        format!("{}/{filename}", dir.trim_end_matches('/'));
                                }
                            } else {
                                activate = false;
                            }
                        }
                    }
                }
                if activate {
                    if row == 0 {
                        self.reduce(Action::ExportDialogValue(true));
                    } else {
                        self.reduce(Action::ExportDialogSubmit);
                    }
                }
                self.dirty = true;
                None
            }
            Action::ExportDialogSubmit => {
                if let Some(dialog) = &self.export_dialog {
                    if dialog.path.trim().is_empty() {
                        self.status_message = "export path required".into();
                    } else {
                        let format = dialog.format;
                        let path = dialog.path.clone();
                        self.export_dialog = None;
                        self.remember_export_dir(&path);
                        self.start_export(format, path);
                    }
                }
                self.dirty = true;
                None
            }
            Action::ExportDialogCancel => {
                self.export_dialog = None;
                self.dirty = true;
                None
            }
            Action::CopyWizardOpen => {
                self.open_copy_wizard();
                self.dirty = true;
                None
            }
            Action::CopyWizardField(down) => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    wizard.field = if down {
                        (wizard.field + 1) % 5
                    } else {
                        (wizard.field + 4) % 5
                    };
                }
                self.dirty = true;
                None
            }
            Action::CopyWizardClick { row, submit } => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    wizard.field = row.min(4);
                }
                if submit {
                    match row {
                        0 => self.reduce(Action::CopyWizardCycleDirection),
                        1 => self.reduce(Action::CopyWizardCycleFormat),
                        _ => self.reduce(Action::CopyWizardSubmit),
                    };
                }
                self.dirty = true;
                None
            }
            Action::CopyWizardChar(ch) => {
                if let Some(wizard) = self.copy_wizard.as_mut()
                    && matches!(wizard.field, 2..=4)
                    && !ch.is_control()
                {
                    match wizard.field {
                        2 => wizard.table.push(ch),
                        3 => wizard.path.push(ch),
                        _ => wizard.columns.push(ch),
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
                None
            }
            Action::CopyWizardBackspace => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    match wizard.field {
                        2 => {
                            wizard.table.pop();
                        }
                        3 => {
                            wizard.path.pop();
                        }
                        4 => {
                            wizard.columns.pop();
                        }
                        _ => {}
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
                None
            }
            Action::CopyWizardCycleDirection => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    wizard.direction = match wizard.direction {
                        CopyDirection::Import => CopyDirection::Export,
                        CopyDirection::Export => CopyDirection::Import,
                    };
                    if wizard.direction == CopyDirection::Import
                        && !matches!(
                            wizard.format,
                            pgx_db::export::Format::Csv | pgx_db::export::Format::Tsv
                        )
                    {
                        wizard.format = pgx_db::export::Format::Csv;
                    }
                    if wizard.path.is_empty() {
                        wizard.path = format!("export.{}", wizard.format.extension());
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
                None
            }
            Action::CopyWizardCycleFormat => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    let formats: &[pgx_db::export::Format] = match wizard.direction {
                        CopyDirection::Import => {
                            &[pgx_db::export::Format::Csv, pgx_db::export::Format::Tsv]
                        }
                        CopyDirection::Export => &[
                            pgx_db::export::Format::Csv,
                            pgx_db::export::Format::Tsv,
                            pgx_db::export::Format::Json,
                            pgx_db::export::Format::Markdown,
                            pgx_db::export::Format::Sql,
                        ],
                    };
                    let index = formats
                        .iter()
                        .position(|format| *format == wizard.format)
                        .unwrap_or(0);
                    wizard.format = formats[(index + 1) % formats.len()];
                    if !wizard.path.is_empty()
                        && let Some((stem, _)) = wizard.path.rsplit_once('.')
                    {
                        wizard.path = format!("{stem}.{}", wizard.format.extension());
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
                None
            }
            Action::CopyWizardSubmit => {
                if let Some(wizard) = self.copy_wizard.clone() {
                    let table = wizard.table.trim().to_owned();
                    let path = wizard.path.trim().to_owned();
                    if table.is_empty() || path.is_empty() {
                        self.status_message = "copy wizard: table and path required".into();
                    } else if self.read_only && wizard.direction == CopyDirection::Import {
                        self.status_message = r"read-only: \copy import rejected".into();
                    } else {
                        self.pending_copy = Some(CopyRequest {
                            direction: wizard.direction,
                            format: wizard.format,
                            table,
                            path: path.clone(),
                            columns: wizard.columns.trim().to_owned(),
                        });
                        if wizard.direction == CopyDirection::Export {
                            self.remember_export_dir(&path);
                        }
                        self.copy_wizard = None;
                        self.status_message = "copy running".into();
                        self.toasts.show("copy running — Ctrl-c cancels", 20);
                    }
                }
                self.dirty = true;
                None
            }
            Action::CopyWizardCancel => {
                self.copy_wizard = None;
                self.dirty = true;
                None
            }
            Action::CancelCopy => {
                if self.copy_running {
                    self.pending_cancel_copy = true;
                    self.status_message = "cancelling copy".into();
                } else {
                    self.status_message = "no copy running".into();
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerOpen => {
                self.open_snippet_manager();
                self.dirty = true;
                None
            }
            Action::SnippetManagerMove(down) => {
                if let Some(manager) = self.snippet_manager.as_mut()
                    && manager.editing.is_none()
                {
                    let count = self.snippets.snippets.len();
                    if count > 0 {
                        manager.selected = if down {
                            (manager.selected + 1).min(count - 1)
                        } else {
                            manager.selected.saturating_sub(1)
                        };
                    }
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerNew => {
                if let Some(manager) = self.snippet_manager.as_mut() {
                    manager.editing = Some(SnippetEdit {
                        original: None,
                        field: 0,
                        name: String::new(),
                        body: String::new(),
                        description: String::new(),
                    });
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerEdit => {
                let selected = self
                    .snippet_manager
                    .as_ref()
                    .map(|manager| manager.selected)
                    .unwrap_or(0);
                let name = self.snippet_names().get(selected).cloned();
                if let Some(name) = name
                    && let Some(snippet) = self.snippets.get(&name).cloned()
                    && let Some(manager) = self.snippet_manager.as_mut()
                {
                    manager.editing = Some(SnippetEdit {
                        original: Some(name.clone()),
                        field: 0,
                        name,
                        body: snippet.body,
                        description: snippet.description,
                    });
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerDelete => {
                if let Some(manager) = self.snippet_manager.as_ref()
                    && manager.editing.is_none()
                {
                    let names = self.snippet_names();
                    if let Some(name) = names.get(manager.selected).cloned() {
                        self.snippets.remove(&name);
                        if let Some(path) = &self.snippets_path
                            && let Err(error) = self.snippets.save_to_path(path)
                        {
                            self.status_message = format!("snippet delete failed: {error}");
                        } else {
                            self.status_message = format!("snippet removed: {name}");
                        }
                        if let Some(manager) = self.snippet_manager.as_mut() {
                            manager.selected = manager
                                .selected
                                .min(self.snippets.snippets.len().saturating_sub(1));
                        }
                    }
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerField(down) => {
                if let Some(edit) = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.as_mut())
                {
                    edit.field = if down {
                        (edit.field + 1) % 3
                    } else {
                        (edit.field + 2) % 3
                    };
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerClick { row, activate } => {
                let editing = self
                    .snippet_manager
                    .as_ref()
                    .is_some_and(|manager| manager.editing.is_some());
                if editing {
                    if let Some(edit) = self
                        .snippet_manager
                        .as_mut()
                        .and_then(|manager| manager.editing.as_mut())
                    {
                        edit.field = row.min(2);
                    }
                } else {
                    let count = self.snippet_names().len();
                    if let Some(manager) = self.snippet_manager.as_mut()
                        && count > 0
                    {
                        manager.selected = row.min(count - 1);
                        if activate {
                            self.reduce(Action::SnippetManagerEdit);
                        }
                    }
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerChar(ch) => {
                if let Some(edit) = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.as_mut())
                    && !ch.is_control()
                {
                    match edit.field {
                        0 => edit.name.push(ch),
                        1 => edit.body.push(ch),
                        _ => edit.description.push(ch),
                    }
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerBackspace => {
                if let Some(edit) = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.as_mut())
                {
                    match edit.field {
                        0 => {
                            edit.name.pop();
                        }
                        1 => {
                            edit.body.pop();
                        }
                        _ => {
                            edit.description.pop();
                        }
                    }
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerSave => {
                let edit = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.take());
                if let Some(edit) = edit {
                    let result = self
                        .snippets
                        .upsert(&edit.name, &edit.body, &edit.description);
                    match result {
                        Ok(()) => {
                            if let Some(original) = edit.original.as_deref()
                                && original != edit.name.trim()
                            {
                                self.snippets.remove(original);
                            }
                            if let Some(path) = &self.snippets_path
                                && let Err(error) = self.snippets.save_to_path(path)
                            {
                                self.status_message = format!("snippet save failed: {error}");
                            } else {
                                self.status_message =
                                    format!("snippet saved: {}", edit.name.trim());
                            }
                            let names = self.snippet_names();
                            if let Some(manager) = self.snippet_manager.as_mut()
                                && let Some(index) =
                                    names.iter().position(|n| n == edit.name.trim())
                            {
                                manager.selected = index;
                            }
                        }
                        Err(error) => {
                            if let Some(manager) = self.snippet_manager.as_mut() {
                                manager.editing = Some(edit);
                            }
                            self.status_message = error;
                        }
                    }
                }
                self.dirty = true;
                None
            }
            Action::SnippetManagerCancel => {
                let editing_was_open = self
                    .snippet_manager
                    .as_ref()
                    .is_some_and(|manager| manager.editing.is_some());
                if editing_was_open {
                    if let Some(manager) = self.snippet_manager.as_mut() {
                        manager.editing = None;
                    }
                } else {
                    self.snippet_manager = None;
                }
                self.dirty = true;
                None
            }
            Action::KeymapEditorOpen => {
                self.keymap_editor = Some(KeymapEditorState {
                    selected: 0,
                    capturing: false,
                    captured: Vec::new(),
                    conflict: None,
                    message: "Enter rebind · x restore · r reset all · Esc close".into(),
                });
                self.dirty = true;
                None
            }
            Action::KeymapEditorMove(down) => {
                let count = self.keymap_entries().len();
                if let Some(editor) = self.keymap_editor.as_mut()
                    && count > 0
                {
                    editor.selected = if down {
                        (editor.selected + 1).min(count - 1)
                    } else {
                        editor.selected.saturating_sub(1)
                    };
                }
                self.dirty = true;
                None
            }
            Action::KeymapEditorClick { row, activate } => {
                let count = self.keymap_entries().len();
                if let Some(editor) = self.keymap_editor.as_mut()
                    && count > 0
                {
                    editor.selected = row.min(count - 1);
                }
                if activate {
                    self.reduce(Action::KeymapEditorCaptureStart);
                }
                self.dirty = true;
                None
            }
            Action::KeymapEditorCaptureStart => {
                if let Some(editor) = self.keymap_editor.as_mut() {
                    editor.capturing = true;
                    editor.captured.clear();
                    editor.conflict = None;
                    editor.message = "press new keys · Enter finish · Esc cancel".into();
                }
                self.dirty = true;
                None
            }
            Action::KeymapEditorCaptureKey(key) => {
                let Some(editor_snapshot) = self.keymap_editor.as_ref() else {
                    self.dirty = true;
                    return None;
                };
                if !editor_snapshot.capturing {
                    self.dirty = true;
                    return None;
                }
                let selected = editor_snapshot.selected;
                if matches!(key, Key::Esc) {
                    if let Some(editor) = self.keymap_editor.as_mut() {
                        editor.capturing = false;
                        editor.captured.clear();
                        editor.message = "cancelled".into();
                    }
                } else if matches!(key, Key::Enter) && !editor_snapshot.captured.is_empty() {
                    let keys = editor_snapshot.captured.clone();
                    let entries = self.keymap_entries();
                    let target_scope = entries
                        .get(selected)
                        .map(|(id, _, _)| binding_scope(id))
                        .unwrap_or("editor");
                    let conflict = entries.iter().find(|(id, existing, _)| {
                        Some(id.as_str())
                            != entries.get(selected).map(|(target, _, _)| target.as_str())
                            && binding_scope(id) == target_scope
                            && (existing == &keys
                                || existing.starts_with(&keys)
                                || keys.starts_with(existing))
                    });
                    if let Some((conflict_id, other_keys, _)) = conflict {
                        let message = format!(
                            "conflict with {conflict_id} ({})",
                            other_keys
                                .iter()
                                .map(pgx_edit::keymap::key_label)
                                .collect::<Vec<_>>()
                                .join(" ")
                        );
                        if let Some(editor) = self.keymap_editor.as_mut() {
                            editor.conflict = Some(message);
                            editor.message = "conflict — press keys to retry".into();
                            editor.captured.clear();
                        }
                    } else if let Some((target_id, _, _)) = entries.get(selected).cloned() {
                        let tokens = keys
                            .iter()
                            .map(pgx_edit::keymap::key_to_config)
                            .collect::<Vec<_>>();
                        let label = keys
                            .iter()
                            .map(pgx_edit::keymap::key_label)
                            .collect::<Vec<_>>()
                            .join(" ");
                        self.keymap_overrides.insert(target_id.clone(), tokens);
                        self.rebuild_keymap();
                        self.persist_settings();
                        if let Some(editor) = self.keymap_editor.as_mut() {
                            editor.capturing = false;
                            editor.captured.clear();
                            editor.conflict = None;
                            editor.message = format!("bound {target_id} to {label}");
                        }
                    }
                } else if let Some(editor) = self.keymap_editor.as_mut()
                    && editor.captured.len() < 3
                {
                    editor.captured.push(key);
                }
                self.dirty = true;
                None
            }
            Action::KeymapEditorClear => {
                let selected = self
                    .keymap_editor
                    .as_ref()
                    .map(|editor| editor.selected)
                    .unwrap_or(0);
                if let Some((id, _, _)) = self.keymap_entries().get(selected) {
                    let id = id.clone();
                    self.keymap_overrides.remove(&id);
                    self.rebuild_keymap();
                    self.persist_settings();
                    if let Some(editor) = self.keymap_editor.as_mut() {
                        editor.message = format!("restored default for {id}");
                        editor.conflict = None;
                    }
                }
                self.dirty = true;
                None
            }
            Action::KeymapEditorReset => {
                self.keymap_overrides.clear();
                self.rebuild_keymap();
                self.persist_settings();
                if let Some(editor) = self.keymap_editor.as_mut() {
                    editor.message = "all keymap overrides reset".into();
                    editor.capturing = false;
                    editor.captured.clear();
                    editor.conflict = None;
                }
                self.dirty = true;
                None
            }
            Action::KeymapEditorCancel => {
                self.keymap_editor = None;
                self.dirty = true;
                None
            }
            Action::MacroManagerOpen => {
                self.macro_manager = Some(MacroManagerState::default());
                self.dirty = true;
                None
            }
            Action::MacroManagerMove(down) => {
                if let Some(manager) = self.macro_manager.as_mut() {
                    let count = self.macros.macros.len();
                    if count > 0 {
                        manager.selected = if down {
                            (manager.selected + 1).min(count - 1)
                        } else {
                            manager.selected.saturating_sub(1)
                        };
                    }
                }
                self.dirty = true;
                None
            }
            Action::MacroManagerClick { row, activate } => {
                let count = self.macros.macros.len();
                if let Some(manager) = self.macro_manager.as_mut()
                    && count > 0
                {
                    manager.selected = row.min(count - 1);
                }
                if activate {
                    self.reduce(Action::MacroManagerPlay);
                }
                self.dirty = true;
                None
            }
            Action::MacroManagerPlay => {
                let selected = self
                    .macro_manager
                    .as_ref()
                    .map(|manager| manager.selected)
                    .unwrap_or(0);
                if let Some(name) = self.macro_names().get(selected).cloned() {
                    self.play_macro(&name);
                }
                self.dirty = true;
                None
            }
            Action::MacroManagerDelete => {
                let selected = self
                    .macro_manager
                    .as_ref()
                    .map(|manager| manager.selected)
                    .unwrap_or(0);
                if let Some(name) = self.macro_names().get(selected).cloned() {
                    self.macros.remove(&name);
                    self.save_macros();
                    if let Some(manager) = self.macro_manager.as_mut() {
                        manager.selected = manager
                            .selected
                            .min(self.macros.macros.len().saturating_sub(1));
                    }
                    self.status_message = format!("macro removed: {name}");
                }
                self.dirty = true;
                None
            }
            Action::MacroManagerRecordToggle => {
                if self.macro_recording.is_some() {
                    self.stop_macro_recording();
                } else {
                    self.mode = Mode::Command;
                    self.command = "macro record ".into();
                    self.macro_manager = None;
                    self.status_message = "macro record name".into();
                }
                self.dirty = true;
                None
            }
            Action::MacroManagerCancel => {
                self.macro_manager = None;
                self.dirty = true;
                None
            }
            Action::MacroStop => {
                self.stop_macro_recording();
                self.dirty = true;
                None
            }
            other => Some(other),
        }
    }
}
