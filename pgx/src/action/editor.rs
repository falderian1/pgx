use super::*;

impl AppState {
    pub(super) fn editor_key(&mut self, key: Key) {
        // Editor search/replace prompt (started by / in normal mode).
        if self.editor_searching {
            match key {
                Key::Ctrl('r') => {
                    self.editor_search_regex = !self.editor_search_regex;
                    self.refresh_editor_search_status();
                }
                Key::Tab => {
                    self.editor_search_replacing = !self.editor_search_replacing;
                    if self.editor_search_replacing {
                        self.status_message = format!(
                            "replace with: {}",
                            if self.editor_search_replacement.is_empty() {
                                "(empty)"
                            } else {
                                &self.editor_search_replacement
                            }
                        );
                    } else {
                        self.refresh_editor_search_status();
                    }
                }
                Key::Char(ch) => {
                    if self.editor_search_replacing {
                        self.editor_search_replacement.push(ch);
                    } else {
                        self.editor_search.push(ch);
                    }
                    self.refresh_editor_search_status();
                }
                Key::Backspace => {
                    if self.editor_search_replacing {
                        self.editor_search_replacement.pop();
                    } else {
                        self.editor_search.pop();
                    }
                    self.refresh_editor_search_status();
                }
                Key::Enter => {
                    if self.editor_search_replacing {
                        match self.editor.replace_all(
                            &self.editor_search,
                            &self.editor_search_replacement,
                            self.editor_search_regex,
                        ) {
                            Ok(count) if count > 0 => {
                                self.status_message = format!("replaced {count} matches");
                            }
                            Ok(_) => self.status_message = "no matches".into(),
                            Err(error) => self.status_message = format!("bad regex: {error}"),
                        }
                    } else {
                        match self.editor.search_with(
                            &self.editor_search,
                            true,
                            self.editor_search_regex,
                        ) {
                            Ok(count) if count > 0 => {
                                self.status_message =
                                    format!("{count} matches · found: {}", self.editor_search);
                            }
                            Ok(_) => self.status_message = "no matches".into(),
                            Err(error) => self.status_message = format!("bad regex: {error}"),
                        }
                    }
                    self.editor_searching = false;
                    self.editor_search_replacing = false;
                }
                Key::Esc => {
                    self.editor_searching = false;
                    self.editor_search_replacing = false;
                    self.editor_search_regex = false;
                    self.editor_search.clear();
                    self.editor_search_replacement.clear();
                }
                _ => {}
            }
            self.dirty = true;
            return;
        }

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
                Key::Delete => {
                    command::apply(&mut self.editor, Command::DeleteForward);
                }
                Key::CtrlBackspace => {
                    command::apply(&mut self.editor, Command::DeleteWordBackward);
                }
                Key::CtrlDelete => {
                    command::apply(&mut self.editor, Command::DeleteWordForward);
                }
                Key::Ctrl('k') => {
                    command::apply(&mut self.editor, Command::DeleteLine);
                }
                Key::Ctrl('l') => {
                    command::apply(&mut self.editor, Command::ClearEditor);
                }
                Key::Left => command::apply(&mut self.editor, Command::Motion(Motion::Left)),
                Key::Right => command::apply(&mut self.editor, Command::Motion(Motion::Right)),
                Key::Up => command::apply(&mut self.editor, Command::Motion(Motion::Up)),
                Key::Down => command::apply(&mut self.editor, Command::Motion(Motion::Down)),
                Key::Home => command::apply(&mut self.editor, Command::Motion(Motion::LineStart)),
                Key::End => command::apply(&mut self.editor, Command::Motion(Motion::LineEnd)),
                Key::Ctrl('a') => {
                    command::apply(&mut self.editor, Command::Motion(Motion::LineStart));
                }
                Key::Ctrl('e') => {
                    command::apply(&mut self.editor, Command::Motion(Motion::LineEnd));
                }
                Key::Esc => {
                    if self.casual_editing {
                        let head = self.editor.selection.head();
                        self.editor
                            .set_selection(pgx_edit::selection::Selection::point(head));
                    }
                    self.editor.set_mode(EditorMode::Normal);
                }
                _ => {}
            }
            self.dirty = true;
            return;
        }

        // Casual idle mode: Enter is the edit hotkey beside `i`/`a`/`o`.
        if self.casual_editing && matches!(key, Key::Enter) {
            command::apply(&mut self.editor, Command::InsertBefore);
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
            } else if matches!(command, Command::SearchNext | Command::SearchPrev) {
                let forward = matches!(command, Command::SearchNext);
                if self.editor.search(&self.editor_search, forward) {
                    self.status_message = format!("found: {}", self.editor_search);
                } else {
                    self.status_message = format!("not found: {}", self.editor_search);
                }
                self.dirty = true;
            } else if matches!(command, Command::SearchStart) {
                self.editor_searching = true;
                self.editor_search.clear();
                self.editor_search_regex = false;
                self.editor_search_replacing = false;
                self.editor_search_replacement.clear();
                self.dirty = true;
            } else {
                command::apply(&mut self.editor, command);
            }
        } else if !self.keymap.is_prefix(&self.key_prefix) {
            self.key_prefix.clear();
        }
        self.dirty = true;
    }
}
