use super::*;

impl AppState {
    pub(super) fn submit_command(&mut self, command: &str) {
        if command.is_empty() {
            return;
        }
        let mut parts = command.split_whitespace();
        let verb = parts.next().unwrap_or("");
        match verb {
            "q" | "quit" => self.request_quit(),
            "open" | "edit" => {
                let path = command.strip_prefix(verb).unwrap_or("").trim();
                if path.is_empty() {
                    self.open_recent_files_picker();
                } else {
                    self.open_file(path);
                }
            }
            "recent" | "recent-files" => self.open_recent_files_picker(),
            "write" | "w" => {
                let path = command.strip_prefix(verb).unwrap_or("").trim();
                self.write_file((!path.is_empty()).then_some(path));
            }
            "runfile" | "source" => {
                let path = command.strip_prefix(verb).unwrap_or("").trim();
                if path.is_empty() {
                    self.status_message = "usage: :runfile <path>".into();
                    self.dirty = true;
                } else {
                    self.run_file(path);
                }
            }
            "rename" => {
                let name = command.strip_prefix("rename").unwrap_or("").trim();
                self.rename_tab(name);
            }
            "format" => self.format_sql_buffer(),
            "replace" => {
                let rest = command.strip_prefix("replace").unwrap_or("").trim();
                let mut pieces = rest.splitn(2, char::is_whitespace);
                let pattern = pieces.next().unwrap_or("");
                let replacement = pieces.next().unwrap_or("");
                if pattern.is_empty() {
                    self.status_message = "usage: :replace <pattern> <replacement>".into();
                } else {
                    match self
                        .editor
                        .replace_all(pattern, replacement, self.editor_search_regex)
                    {
                        Ok(count) if count > 0 => {
                            self.sync_active_tab();
                            self.status_message = format!("replaced {count} matches");
                        }
                        Ok(_) => self.status_message = "no matches".into(),
                        Err(error) => self.status_message = format!("bad regex: {error}"),
                    }
                }
                self.dirty = true;
            }
            "edits" => {
                if self.data_edits.is_empty() {
                    self.status_message = "no staged edits".into();
                    self.dirty = true;
                } else {
                    let mut text = format!("{} staged edit(s)\n\n", self.data_edits.len());
                    for (index, edit) in self.data_edits.iter().enumerate() {
                        text.push_str(&format!("{}. {}\n", index + 1, edit.sql));
                    }
                    self.pager.open(&text);
                    self.status_message = "staged edits".into();
                    self.dirty = true;
                }
            }
            "commit-edits" | "commit" => self.reduce(Action::DataEditCommit),
            "rollback-edits" | "rollback" => self.reduce(Action::DataEditRollback),
            "delete-row" => self.reduce(Action::DataDeleteRow),
            "insert-row" => {
                let rest = command.strip_prefix("insert-row").unwrap_or("").trim();
                self.insert_row_command(rest);
            }
            "pin" => self.reduce(Action::GridPinResult),
            "pinned" => self.reduce(Action::PickerOpenPinned),
            "columns" => self.reduce(Action::PickerOpenColumns),
            "plans" => self.reduce(Action::PickerOpenPlans),
            "compare-plans" | "plan-diff" => self.reduce(Action::ComparePlans),
            "compare" | "compare-results" => self.compare_results(),
            "lineage" => self.reduce(Action::ShowLineage),
            "themes" | "theme-gallery" => self.reduce(Action::PickerOpenThemes),
            "designs" | "design-gallery" => self.reduce(Action::PickerOpenDesigns),
            "run" => {
                let whole = matches!(parts.next(), Some("all") | Some("buffer"));
                let confirm = self.pending_confirm.is_some();
                self.start_run(whole, confirm);
            }
            "cancel" => {
                if self.running {
                    self.cancel_flag.store(true, Ordering::SeqCst);
                    self.status_message = "cancelling".into();
                    self.pending_cancel = true;
                } else {
                    self.status_message = "nothing running".into();
                }
            }
            "export" => {
                let first = parts.next();
                let path_arg = parts.next();
                if first.is_none() {
                    self.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
                } else {
                    let format = first
                        .and_then(pgx_db::export::Format::parse)
                        .unwrap_or(pgx_db::export::Format::Csv);
                    match path_arg {
                        Some(path) => {
                            let path = path.to_owned();
                            self.remember_export_dir(&path);
                            self.reduce(Action::ExportTo(format, path));
                        }
                        None if pgx_db::export::Format::parse(first.unwrap_or("")).is_some() => {
                            self.reduce(Action::ExportDialogOpen(format));
                        }
                        None => {
                            let path = first.unwrap_or("").to_owned();
                            self.remember_export_dir(&path);
                            self.reduce(Action::ExportTo(format, path));
                        }
                    }
                }
            }
            "sort-reset" => self.reduce(Action::GridSortReset),
            "copywizard" | "copy-wizard" => self.reduce(Action::CopyWizardOpen),
            "keymap" | "keys" => {
                if matches!(parts.next(), Some("reset")) {
                    self.status_message = "keymap reset".into();
                    self.reduce(Action::KeymapEditorReset);
                } else {
                    self.reduce(Action::KeymapEditorOpen);
                }
            }
            "pager" => match parts.next() {
                Some("regex") => self.reduce(Action::PagerSearchToggleRegex),
                Some("case") => self.reduce(Action::PagerSearchToggleCase),
                _ => self.reduce(Action::PagerOpen),
            },
            "diff" | "schemadiff" | "schema-diff" => {
                let rest = command
                    .split_once(char::is_whitespace)
                    .map(|(_, rest)| rest.trim())
                    .unwrap_or("");
                let mut args = rest.split_whitespace();
                let left = args.next().unwrap_or("").to_owned();
                let right = args.next().unwrap_or("").to_owned();
                if left.is_empty() || right.is_empty() {
                    self.status_message =
                        "usage: :diff <connection-a> <connection-b> (saved names or URLs)".into();
                } else {
                    self.pending_schema_diff = Some(SchemaDiffRequest { left, right });
                    self.status_message = "loading schema diff".into();
                }
            }
            "config" => {
                let sub = parts.next().unwrap_or("");
                let path = parts.next().unwrap_or("");
                if path.is_empty() {
                    self.status_message = "usage: :config export|import <path>".into();
                } else if sub == "export" {
                    let portable = PortableConfig {
                        keymap_overrides: self.keymap_overrides.clone(),
                        macros: self.macros.clone(),
                    };
                    match toml::to_string_pretty(&portable)
                        .map_err(|error| error.to_string())
                        .and_then(|text| {
                            std::fs::write(path, text).map_err(|error| error.to_string())
                        }) {
                        Ok(()) => {
                            self.status_message = format!("exported keymap + macros to {path}")
                        }
                        Err(error) => {
                            self.status_message = format!("config export failed: {error}")
                        }
                    }
                } else if sub == "import" {
                    match std::fs::read_to_string(path)
                        .map_err(|error| error.to_string())
                        .and_then(|text| {
                            toml::from_str::<PortableConfig>(&text)
                                .map_err(|error| error.to_string())
                        }) {
                        Ok(portable) => {
                            self.keymap_overrides = portable.keymap_overrides;
                            self.macros = portable.macros;
                            self.rebuild_keymap();
                            self.status_message = format!("imported keymap + macros from {path}");
                            self.save_macros();
                            self.persist_settings();
                        }
                        Err(error) => {
                            self.status_message = format!("config import failed: {error}")
                        }
                    }
                } else {
                    self.status_message = "usage: :config export|import <path>".into();
                }
            }
            "macro" | "macros" => {
                let rest = command
                    .split_once(char::is_whitespace)
                    .map(|(_, rest)| rest.trim())
                    .unwrap_or("");
                let mut sub = rest.splitn(2, char::is_whitespace);
                let action = sub.next().unwrap_or("");
                let tail = sub.next().unwrap_or("").trim();
                match action {
                    "" | "list" => self.reduce(Action::MacroManagerOpen),
                    "add" | "set" => {
                        let mut pieces = tail.splitn(2, char::is_whitespace);
                        let name = pieces.next().unwrap_or("");
                        let body = pieces.next().unwrap_or("").trim();
                        if body.is_empty() {
                            let body = self.editor.buffer.text();
                            match self.macros.upsert(name, &body, "") {
                                Ok(()) => {
                                    self.status_message =
                                        format!("macro saved from buffer: {name}");
                                    self.save_macros();
                                }
                                Err(error) => self.status_message = error,
                            }
                        } else {
                            match self.macros.upsert(name, body, "") {
                                Ok(()) => {
                                    self.status_message = format!("macro saved: {name}");
                                    self.save_macros();
                                }
                                Err(error) => self.status_message = error,
                            }
                        }
                    }
                    "record" => {
                        let name = tail.split_whitespace().next().unwrap_or("");
                        if name.is_empty() {
                            self.status_message = "usage: :macro record <name>".into();
                        } else if self.macro_recording.is_some() {
                            self.status_message =
                                "already recording a macro — :macro stop first".into();
                        } else if let Err(error) = self.macros.upsert(name, " ", "recording") {
                            self.status_message = error;
                        } else {
                            self.macros.remove(name);
                            self.macro_recording = Some(MacroRecording {
                                name: name.to_owned(),
                                body: String::new(),
                            });
                            self.status_message =
                                format!("recording macro {name} — run queries then :macro stop");
                        }
                    }
                    "stop" => self.reduce(Action::MacroStop),
                    "play" | "run" => {
                        let name = tail.split_whitespace().next().unwrap_or("");
                        if name.is_empty() {
                            self.status_message = "usage: :macro play <name>".into();
                        } else {
                            self.play_macro(name);
                        }
                    }
                    "del" | "delete" | "remove" => {
                        let name = tail.split_whitespace().next().unwrap_or("");
                        if self.macros.remove(name) {
                            self.status_message = format!("macro removed: {name}");
                            self.save_macros();
                        } else {
                            self.status_message = format!("no such macro: {name}");
                        }
                    }
                    _ => {
                        self.status_message =
                            "usage: :macro [list | add <name> [sql] | record <name> | stop | play <name> | del <name>]".into();
                    }
                }
            }
            "connect" => {
                let url = command["connect".len()..].trim().to_owned();
                if url.is_empty() {
                    self.status_message = "usage: :connect <url>".into();
                } else {
                    self.pending_connect = Some(url);
                    self.status_message = "connecting".into();
                }
            }
            "listen" => {
                let channels: Vec<String> = command["listen".len()..]
                    .split(',')
                    .map(|channel| channel.trim().to_owned())
                    .filter(|channel| !channel.is_empty())
                    .collect();
                if channels.is_empty() {
                    self.status_message = "usage: :listen <channel>[,<channel>]".into();
                } else {
                    self.pending_listen = Some(channels);
                    self.status_message = "listening".into();
                }
            }
            "theme" => {
                let rest = command.strip_prefix("theme").unwrap_or("").trim();
                let mut theme_parts = rest.split_whitespace();
                let first = theme_parts.next().unwrap_or("");
                match first {
                    "" => {
                        self.status_message = format!(
                            "theme: {} (built-in: {}; :themes for gallery; :design for directions)",
                            self.theme_name,
                            pgx_ui::theme::BUILTIN_THEMES.join(", ")
                        );
                    }
                    "import" => {
                        let path = theme_parts.next().unwrap_or("");
                        if path.is_empty() {
                            self.status_message =
                                "usage: :theme import <theme.toml|scheme.conf>".into();
                        } else {
                            let parsed = std::fs::read_to_string(path)
                                .map_err(|error| error.to_string())
                                .and_then(|text| {
                                    toml::from_str::<pgx_ui::theme::Theme>(&text).or_else(
                                        |toml_error| {
                                            pgx_ui::theme::from_terminal_scheme(&text)
                                                .map_err(|scheme_error| {
                                                    format!(
                                                        "TOML ({toml_error}); terminal scheme ({scheme_error})"
                                                    )
                                                })
                                        },
                                    )
                                });
                            match parsed {
                                Ok(theme) => {
                                    self.theme = theme.clone();
                                    self.custom_theme = Some(theme);
                                    self.theme_name = "custom".into();
                                    self.status_message = format!("theme imported: {path}");
                                    self.persist_settings();
                                }
                                Err(error) => {
                                    self.status_message = format!("theme import failed: {error}")
                                }
                            }
                        }
                    }
                    "edit" | "set" => {
                        let key = theme_parts.next().unwrap_or("");
                        let value = theme_parts.next().unwrap_or("");
                        if key.is_empty() || value.is_empty() {
                            self.status_message = "usage: :theme edit <component> <value>".into();
                        } else {
                            let mut theme = self.theme.clone();
                            if theme.set_component(key, value) {
                                self.theme = theme.clone();
                                self.custom_theme = Some(theme);
                                self.theme_name = "custom".into();
                                self.status_message = format!("palette updated: {key} = {value}");
                                self.persist_settings();
                            } else {
                                self.status_message = format!("unknown theme component: {key}");
                            }
                        }
                    }
                    name => self.reduce(Action::SetTheme(name.to_owned())),
                }
            }
            "design" => {
                let name = command["design".len()..].trim();
                if name.is_empty() {
                    self.reduce(Action::PickerOpenDesigns);
                } else {
                    self.apply_design(name);
                }
            }
            "set" => {
                let key = parts.next().unwrap_or("");
                let value = parts.next().unwrap_or("");
                match (key, value) {
                    ("read-only" | "readonly", "on" | "true" | "1") => {
                        self.read_only = true;
                        self.pending_read_only = Some(true);
                        self.status_message = "read-only: on".into();
                        self.persist_settings();
                    }
                    ("read-only" | "readonly", "off" | "false" | "0") => {
                        self.read_only = false;
                        self.pending_read_only = Some(false);
                        self.status_message = "read-only: off".into();
                        self.persist_settings();
                    }
                    ("expand" | "expanded", "on" | "true" | "1") => {
                        self.grid.expanded = true;
                        self.expanded_mode = true;
                        self.status_message = "expanded: on".into();
                    }
                    ("expand" | "expanded", "off" | "false" | "0") => {
                        self.grid.expanded = false;
                        self.expanded_mode = false;
                        self.status_message = "expanded: off".into();
                    }
                    ("wrap", value) if !value.is_empty() => {
                        let on = matches!(value, "on" | "true" | "1");
                        self.pager.wrap = on;
                        self.editor.wrap = on;
                        self.status_message = format!("wrap: {}", if on { "on" } else { "off" });
                    }
                    ("ws" | "whitespace", value) if !value.is_empty() => {
                        let on = matches!(value, "on" | "true" | "1");
                        self.editor.show_whitespace = on;
                        self.status_message =
                            format!("whitespace: {}", if on { "on" } else { "off" });
                    }
                    ("regex", value) if !value.is_empty() => {
                        let on = matches!(value, "on" | "true" | "1");
                        self.editor_search_regex = on;
                        self.status_message =
                            format!("regex search: {}", if on { "on" } else { "off" });
                    }
                    ("confirm-dangerous" | "confirm_dangerous", "on" | "true" | "1") => {
                        self.confirm_dangerous = true;
                        self.status_message = "confirm dangerous: on".into();
                        self.persist_settings();
                    }
                    ("confirm-dangerous" | "confirm_dangerous", "off" | "false" | "0") => {
                        self.confirm_dangerous = false;
                        self.status_message = "confirm dangerous: off".into();
                        self.persist_settings();
                    }
                    ("zebra", "on" | "true" | "1") => {
                        self.grid.zebra = true;
                        self.status_message = "zebra stripes: on".into();
                        self.persist_settings();
                    }
                    ("zebra", "off" | "false" | "0") => {
                        self.grid.zebra = false;
                        self.status_message = "zebra stripes: off".into();
                        self.persist_settings();
                    }
                    ("rownum" | "rownums" | "row-numbers", "on" | "true" | "1") => {
                        self.grid.show_rownums = true;
                        self.status_message = "row numbers: on".into();
                        self.persist_settings();
                    }
                    ("rownum" | "rownums" | "row-numbers", "off" | "false" | "0") => {
                        self.grid.show_rownums = false;
                        self.status_message = "row numbers: off".into();
                        self.persist_settings();
                    }
                    ("filter-only" | "filter_only", "on" | "true" | "1") => {
                        self.grid.filter_only = true;
                        self.status_message = "row filter: on".into();
                        self.clamp_grid();
                    }
                    ("filter-only" | "filter_only", "off" | "false" | "0") => {
                        self.grid.filter_only = false;
                        self.status_message = "row filter: off".into();
                        self.clamp_grid();
                    }
                    ("casual" | "casual-editing", "on" | "true" | "1") => {
                        self.casual_editing = true;
                        self.editor.set_mode(EditorMode::Normal);
                        self.status_message = "casual editing: on".into();
                        self.persist_settings();
                    }
                    ("casual" | "casual-editing", "off" | "false" | "0") => {
                        self.casual_editing = false;
                        self.editor.set_mode(EditorMode::Normal);
                        self.status_message = "casual editing: off".into();
                        self.persist_settings();
                    }
                    ("syntax-hints" | "syntax_hints", "on" | "true" | "1") => {
                        self.syntax_hints = true;
                        self.status_message = "syntax hints: on (feature flag)".into();
                        self.persist_settings();
                    }
                    ("syntax-hints" | "syntax_hints", "off" | "false" | "0") => {
                        self.syntax_hints = false;
                        self.status_message = "syntax hints: off".into();
                        self.persist_settings();
                    }
                    ("compact" | "compact-density", "on" | "true" | "1") => {
                        self.layout.compact = true;
                        self.status_message = "compact density: on".into();
                        self.persist_settings();
                    }
                    ("compact" | "compact-density", "off" | "false" | "0") => {
                        self.layout.compact = false;
                        self.status_message = "compact density: off".into();
                        self.persist_settings();
                    }
                    ("chrome", value @ ("plain" | "rounded" | "double" | "thick")) => {
                        let mut theme = self.theme.clone();
                        theme.chrome = value.to_owned();
                        self.theme = theme.clone();
                        self.custom_theme = Some(theme);
                        self.theme_name = "custom".into();
                        self.status_message = format!("chrome: {value}");
                        self.persist_settings();
                    }
                    ("chrome", "") => {
                        self.status_message =
                            "usage: :set chrome plain|rounded|double|thick".into();
                    }
                    ("chrome", value) => {
                        self.status_message =
                            format!("unknown chrome: {value} (plain|rounded|double|thick)");
                    }
                    ("", _) => self.status_message = "usage: :set <key> <value>".into(),
                    (key, "") => self.status_message = format!("usage: :set {key} <value>"),
                    (key, value) => {
                        self.status_message = format!("unknown setting: {key} {value}");
                    }
                }
            }
            "help" => {
                let rest = command.strip_prefix("help").unwrap_or("").trim();
                if let Some(arg) = rest
                    .strip_prefix("export")
                    .or_else(|| rest.strip_prefix("md"))
                {
                    let path = match arg.trim() {
                        "" => "pgx-help.md",
                        value => value,
                    };
                    let text =
                        pgx_ui::help::markdown_all_with_global(&self.keymap, &self.global_keymap);
                    match std::fs::write(path, text) {
                        Ok(()) => self.status_message = format!("help exported to {path}"),
                        Err(error) => self.status_message = format!("help export failed: {error}"),
                    }
                } else {
                    self.help_tab = match rest.to_ascii_lowercase().as_str() {
                        "commands" => pgx_ui::help::HelpTab::Commands,
                        "schema" => pgx_ui::help::HelpTab::Schema,
                        "cheat" | "shortcuts" => pgx_ui::help::HelpTab::Cheat,
                        "keys" => pgx_ui::help::HelpTab::Keys,
                        _ => self.help_tab,
                    };
                    self.help_open = true;
                }
            }
            "schema" | "map" | "graph" => {
                let rest = command
                    .split_once(char::is_whitespace)
                    .map(|(_, rest)| rest.trim())
                    .unwrap_or("");
                if let Some(path) = rest.strip_prefix("export") {
                    let path = path.trim();
                    if path.is_empty() {
                        self.status_message = "usage: :schema export <file.svg|file.txt>".into();
                    } else if self.schema_graph.tables.is_empty() {
                        self.status_message = "schema graph empty — press r on map first".into();
                    } else {
                        let (text, kind) = if path.to_ascii_lowercase().ends_with(".svg") {
                            (self.schema_graph.to_svg(), "SVG")
                        } else {
                            (self.schema_graph.to_text(), "text")
                        };
                        match std::fs::write(path, text) {
                            Ok(()) => {
                                self.status_message = format!("schema {kind} exported to {path}")
                            }
                            Err(error) => {
                                self.status_message = format!("schema export failed: {error}")
                            }
                        }
                    }
                } else {
                    self.reduce(Action::SchemaMapOpen);
                }
            }
            "snippet" | "snippets" => {
                let rest = command.strip_prefix(verb).unwrap_or("").trim();
                let mut sub = rest.splitn(2, char::is_whitespace);
                let action = sub.next().unwrap_or("");
                let tail = sub.next().unwrap_or("").trim();
                match action {
                    "" | "list" => self.reduce(Action::PickerOpenSnippets),
                    "manage" | "manager" | "ui" => self.reduce(Action::SnippetManagerOpen),
                    "add" | "set" => {
                        let mut pieces = tail.splitn(2, char::is_whitespace);
                        let name = pieces.next().unwrap_or("");
                        let body = pieces.next().unwrap_or("").trim();
                        match self.snippets.upsert(name, body, "") {
                            Ok(()) => {
                                let saved = if let Some(path) = &self.snippets_path {
                                    self.snippets
                                        .save_to_path(path)
                                        .map(|_| true)
                                        .unwrap_or(false)
                                } else {
                                    false
                                };
                                self.status_message = if saved {
                                    format!("snippet saved: {name}")
                                } else {
                                    format!("snippet added: {name} (not persisted)")
                                };
                            }
                            Err(error) => self.status_message = error,
                        }
                    }
                    "del" | "delete" | "remove" => {
                        let name = tail.split_whitespace().next().unwrap_or("");
                        if self.snippets.remove(name) {
                            if let Some(path) = &self.snippets_path
                                && let Err(error) = self.snippets.save_to_path(path)
                            {
                                self.status_message = format!("snippet delete failed: {error}");
                            } else {
                                self.status_message = format!("snippet removed: {name}");
                            }
                        } else {
                            self.status_message = format!("no such snippet: {name}");
                        }
                    }
                    _ => {
                        self.status_message =
                            "usage: :snippet [list | add <name> <sql> | del <name>]".into();
                    }
                }
            }
            "history" => self.reduce(Action::PickerOpenHistory),
            "sql" | "editor" => self.reduce(Action::PageSwitch(Page::Sql)),
            "connections" => self.reduce(Action::PageSwitch(Page::Connections)),
            "settings" => self.reduce(Action::PageSwitch(Page::Settings)),
            "conn" => match parts.next() {
                Some("add") => {
                    let first = parts.next().unwrap_or("").to_owned();
                    let second = parts.next().unwrap_or("").to_owned();
                    // `:conn add <url>` derives the name; `:conn add <name> <url>` names it.
                    let (name, url) = if second.is_empty() {
                        (String::new(), first)
                    } else {
                        (first, second)
                    };
                    if url.is_empty() {
                        self.status_message =
                            "usage: :conn add <url> | :conn add <name> <url>".into();
                    } else {
                        match pgx_db::config::ConnectionConfig::from_url(&url) {
                            Ok(config) => {
                                let name = if name.is_empty() {
                                    config.dbname.clone()
                                } else {
                                    name
                                };
                                match SavedConnection::new(
                                    &name,
                                    &config.host,
                                    config.port,
                                    &config.user,
                                    config.password.clone(),
                                    &config.dbname,
                                    config.sslmode,
                                ) {
                                    Ok(entry) => {
                                        self.connections.upsert(entry);
                                        self.status_message = match self.persist_connections() {
                                            Ok(()) => format!("saved {name} (0600)"),
                                            Err(error) => format!("save failed: {error}"),
                                        };
                                    }
                                    Err(message) => self.status_message = message,
                                }
                            }
                            Err(error) => {
                                self.status_message = format!("invalid connection: {error}")
                            }
                        }
                    }
                }
                Some("remove") => {
                    let name = parts.next().unwrap_or("").to_owned();
                    if self.connections.remove(&name) {
                        self.clamp_conn();
                        self.status_message = match self.persist_connections() {
                            Ok(()) => format!("deleted {name}"),
                            Err(error) => format!("save failed: {error}"),
                        };
                    } else {
                        self.status_message = format!("no such connection: {name}");
                    }
                }
                Some("connect") => {
                    let name = parts.next().unwrap_or("").to_owned();
                    match self.connections.get(&name).cloned() {
                        Some(entry) => {
                            self.pending_connect_saved = Some(entry.clone());
                            self.status_message = format!("connecting {name}");
                        }
                        None => self.status_message = format!("no such connection: {name}"),
                    }
                }
                Some("duplicate" | "dup") => {
                    self.reduce(Action::ConnDuplicate);
                }
                Some("rename") => {
                    let rest = command
                        .split_once("rename")
                        .map(|(_, rest)| rest.trim())
                        .unwrap_or("");
                    let args: Vec<&str> = rest.split_whitespace().collect();
                    let (old, new) = match args.as_slice() {
                        [new] => {
                            let old = self
                                .connections
                                .entries()
                                .get(self.conn_selected)
                                .map(|entry| entry.name.clone());
                            (old.unwrap_or_default(), (*new).to_owned())
                        }
                        [old, new, ..] => ((*old).to_owned(), (*new).to_owned()),
                        _ => {
                            self.status_message = "usage: :conn rename [old] <new>".into();
                            return;
                        }
                    };
                    self.rename_connection(&old, &new);
                }
                Some("test") => {
                    let name = parts.next().unwrap_or("").to_owned();
                    match self.connections.get(&name).cloned() {
                        Some(entry) => {
                            self.pending_conn_test = Some(entry.clone());
                            self.status_message = format!("testing {}", entry.name);
                        }
                        None => {
                            if let Some(entry) =
                                self.connections.entries().get(self.conn_selected).cloned()
                            {
                                self.pending_conn_test = Some(entry.clone());
                                self.status_message = format!("testing {}", entry.name);
                            } else {
                                self.status_message = "no saved connection to test".into();
                            }
                        }
                    }
                }
                Some("copy") => self.reduce(Action::ConnCopyHandle),
                _ => self.reduce(Action::PageSwitch(Page::Connections)),
            },
            "conninfo" => self.reduce(Action::ConnInfo),
            other => self.status_message = format!("unknown command: {other}"),
        }
    }
}
