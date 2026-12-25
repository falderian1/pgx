use super::*;

impl AppState {
    pub(super) fn reduce_workspace_dispatch(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::SchemaMapOpen => {
                self.help_open = false;
                self.pager.open = false;
                self.context.close();
                self.picker.close();
                self.picker_mode = PickerMode::None;
                self.page = Page::Schema;
                self.layout.maximized = None;
                self.schema_drag = None;
                self.schema_menu_target = None;
                self.clear_transient();
                self.schema_map.filtering = false;
                self.schema_map.filter.clear();
                self.schema_map.clamp(self.schema_graph.tables.len());
                self.schema_map.normalize_selection(&self.schema_graph);
                if self.schema_graph.tables.is_empty() {
                    if self.connected {
                        self.pending_graph_refresh = true;
                        self.status_message = "loading schema graph".into();
                    } else {
                        self.status_message = "not connected — :connect <url>".into();
                    }
                } else {
                    self.status_message = "schema graph".into();
                }
                self.focus_schema_view();
                self.dirty = true;
                None
            }
            Action::SchemaMapClose => {
                self.page = Page::Sql;
                self.schema_map.filtering = false;
                self.schema_drag = None;
                self.schema_menu_target = None;
                self.status_message.clear();
                self.dirty = true;
                None
            }
            Action::SchemaMapFit => {
                if self.page == Page::Schema {
                    if let Some(area) = self.schema_area() {
                        pgx_ui::schema_map::fit_view(
                            &mut self.schema_map,
                            &self.schema_graph,
                            area,
                        );
                        self.status_message = format!("fit graph · zoom {}", self.schema_map.zoom);
                    }
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapCycleFocus => {
                if self.page == Page::Schema {
                    self.schema_map.cycle_focus_mode();
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.status_message =
                        format!("schema view: {}", self.schema_map.focus_mode_label());
                    self.schema_map.offset_x = 0;
                    self.schema_map.offset_y = 0;
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapToggleEdgeLabels => {
                if self.page == Page::Schema {
                    self.schema_map.show_edge_labels = !self.schema_map.show_edge_labels;
                    self.status_message = format!(
                        "edge labels: {}",
                        if self.schema_map.show_edge_labels {
                            "on"
                        } else {
                            "off"
                        }
                    );
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapToggleLayout => {
                if self.page == Page::Schema {
                    self.schema_map.compact_layout = !self.schema_map.compact_layout;
                    self.schema_map.offset_x = 0;
                    self.schema_map.offset_y = 0;
                    self.status_message = format!(
                        "schema layout: {}",
                        if self.schema_map.compact_layout {
                            "grid"
                        } else {
                            "layered"
                        }
                    );
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapOpenInTree => {
                if self.page == Page::Schema
                    && let Some(table) = self.schema_graph.tables.get(self.schema_map.selected)
                {
                    let id = format!("{}.{}", table.schema, table.name);
                    self.page = Page::Sql;
                    self.layout.maximized = None;
                    self.focus = Pane::Tree;
                    if self.tree_nodes.contains_key(&id) {
                        self.tree.selected = id;
                        self.status_message = "focused in schema tree".into();
                    } else {
                        self.tree.selected = id;
                        self.status_message = "table not loaded in tree — press r".into();
                    }
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapDrag { x, y } => {
                if self.page == Page::Schema {
                    if let Some((prev_x, prev_y)) = self.schema_drag {
                        let dx = i32::from(prev_x) - i32::from(x);
                        let dy = i32::from(prev_y) - i32::from(y);
                        self.schema_map.offset_x = (self.schema_map.offset_x + dx).max(0);
                        self.schema_map.offset_y = (self.schema_map.offset_y + dy).max(0);
                        self.clamp_schema_view();
                    }
                    self.schema_drag = Some((x, y));
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapDragEnd => {
                self.schema_drag = None;
                None
            }
            Action::SchemaContextOpen { x, y, table } => {
                if self.page == Page::Schema && table < self.schema_graph.tables.len() {
                    self.schema_map.selected = table;
                    self.schema_menu_target = Some(table);
                    self.context.show(
                        x,
                        y,
                        vec![
                            pgx_ui::context_menu::Item {
                                id: "schema_query",
                                label: "query table",
                            },
                            pgx_ui::context_menu::Item {
                                id: "schema_copy_table",
                                label: "copy table name",
                            },
                            pgx_ui::context_menu::Item {
                                id: "schema_copy_quoted",
                                label: "copy quoted identifier",
                            },
                            pgx_ui::context_menu::Item {
                                id: "schema_copy_select",
                                label: "copy SELECT",
                            },
                            pgx_ui::context_menu::Item {
                                id: "schema_open_tree",
                                label: "open in schema tree",
                            },
                            pgx_ui::context_menu::Item {
                                id: "schema_filter",
                                label: "filter graph",
                            },
                        ],
                    );
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapPan { dx, dy } => {
                if self.page == Page::Schema {
                    self.schema_map.offset_x = (self.schema_map.offset_x + dx as i32).max(0);
                    self.schema_map.offset_y = (self.schema_map.offset_y + dy as i32).max(0);
                    self.clamp_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapZoom(delta) => {
                if self.page == Page::Schema && delta != 0 {
                    if delta > 0 {
                        self.schema_map.zoom_in();
                    } else {
                        self.schema_map.zoom_out();
                    }
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapReset => {
                if self.page == Page::Schema {
                    self.schema_map.offset_x = 0;
                    self.schema_map.offset_y = 0;
                    self.clamp_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapSelect(index) => {
                if self.page == Page::Schema
                    && index < self.schema_graph.tables.len()
                    && self
                        .schema_map
                        .filtered_indices(&self.schema_graph)
                        .contains(&index)
                {
                    self.schema_map.selected = index;
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapStep(direction) => {
                if self.page == Page::Schema && direction != 0 {
                    self.schema_map
                        .select_next(direction > 0, &self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapSelectEdge(end) => {
                if self.page == Page::Schema {
                    self.schema_map.select_edge(end, &self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapFilterStart => {
                if self.page == Page::Schema {
                    self.schema_map.filtering = true;
                    self.schema_map.filter.clear();
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapFilterChar(ch) => {
                if self.page == Page::Schema && self.schema_map.filtering {
                    self.schema_map.filter.push(ch);
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapFilterBackspace => {
                if self.page == Page::Schema && self.schema_map.filtering {
                    self.schema_map.filter.pop();
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapFilterSubmit => {
                if self.page == Page::Schema {
                    self.schema_map.filtering = false;
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapFilterCancel => {
                if self.page == Page::Schema {
                    self.schema_map.filtering = false;
                    self.schema_map.filter.clear();
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
                None
            }
            Action::SchemaMapQuery => {
                if self.page == Page::Schema
                    && let Some(table) = self
                        .schema_graph
                        .tables
                        .get(self.schema_map.selected)
                        .cloned()
                {
                    let sql = format!(
                        "SELECT * FROM {}.{} LIMIT 100;",
                        quote_identifier(&table.schema),
                        quote_identifier(&table.name)
                    );
                    let text = self.editor.buffer.text();
                    let prefix = if text.is_empty() || text.ends_with('\n') {
                        ""
                    } else {
                        "\n"
                    };
                    command::apply(
                        &mut self.editor,
                        Command::InsertText(format!("{prefix}{sql}\n")),
                    );
                    self.page = Page::Sql;
                    self.focus = Pane::Editor;
                    self.status_message = "SELECT inserted".into();
                }
                self.dirty = true;
                None
            }
            Action::TabCreate => {
                self.save_active_editor();
                self.tabs.create();
                self.tab_editors.resize_with(self.tabs.len(), || None);
                self.load_active_tab();
                self.focus = Pane::Editor;
                self.status_message = "tab created".into();
                self.dirty = true;
                None
            }
            Action::TabRenameStart => {
                self.sync_active_tab();
                self.command = "rename ".into();
                self.mode = Mode::Command;
                self.status_message = "type tab name · Enter save · Esc cancel".into();
                self.dirty = true;
                None
            }
            Action::TabSwitch(index) => {
                if index >= self.tabs.len() {
                    self.status_message = format!("no tab {} — Space n creates one", index + 1);
                    self.dirty = true;
                    return None;
                }
                if index != self.tabs.active {
                    self.save_active_editor();
                    self.tabs.switch(index);
                    self.load_active_tab();
                    self.focus = Pane::Editor;
                    self.dirty = true;
                }
                self.status_message = format!("tab {}/{}", index + 1, self.tabs.len());
                self.dirty = true;
                None
            }
            Action::TabClose => {
                let old_len = self.tabs.len();
                let old_active = self.tabs.active;
                self.tabs.close_active();
                if self.tabs.len() < old_len {
                    if old_active < self.tab_editors.len() {
                        self.tab_editors.remove(old_active);
                    }
                    self.load_active_tab();
                }
                self.status_message = "tab closed".into();
                self.dirty = true;
                None
            }
            Action::PageSwitch(page) => {
                self.page = page;
                self.layout_drag = None;
                if page != Page::Sql {
                    self.layout.maximized = None;
                }
                self.schema_drag = None;
                self.schema_menu_target = None;
                self.clear_transient();
                self.completion.close();
                self.picker.close();
                self.picker_mode = PickerMode::None;
                if page == Page::History {
                    self.clamp_history();
                }
                if page == Page::Settings {
                    self.focus = Pane::Results;
                }
                if page == Page::Connections {
                    self.focus = if self.conn_form.is_some() {
                        Pane::Results
                    } else {
                        Pane::Tree
                    };
                }
                if page == Page::Schema {
                    self.schema_map.clamp(self.schema_graph.tables.len());
                    self.schema_map.normalize_selection(&self.schema_graph);
                    if self.schema_graph.tables.is_empty() {
                        if self.connected {
                            self.pending_graph_refresh = true;
                            self.status_message = "loading schema graph".into();
                        } else {
                            self.status_message = "not connected — :connect <url>".into();
                        }
                    } else {
                        self.status_message = "schema graph".into();
                    }
                    self.focus_schema_view();
                }
                self.dirty = true;
                None
            }
            Action::PanelSwitch(tab) => {
                self.panel_tab = tab;
                if tab == PanelTab::Output {
                    self.notifications_unseen = 0;
                }
                self.dirty = true;
                None
            }
            Action::HistoryMove(down) => {
                self.clamp_history();
                let len = self.history_filtered().len();
                if len > 0 {
                    self.history_selected = if down {
                        (self.history_selected + 1).min(len - 1)
                    } else {
                        self.history_selected.saturating_sub(1)
                    };
                }
                self.clamp_history();
                self.dirty = true;
                None
            }
            Action::HistorySelect(index) => {
                self.history_selected = index;
                self.clamp_history();
                self.dirty = true;
                None
            }
            Action::HistoryToggleScope => {
                if self.connected {
                    self.history_scope_all = !self.history_scope_all;
                    self.history_selected = 0;
                    self.history_top = 0;
                    self.clamp_history();
                    self.status_message = if self.history_scope_all {
                        "history: all connections".into()
                    } else {
                        format!("history: {}", self.connection_label)
                    };
                } else {
                    self.status_message = "history: all connections (not connected)".into();
                }
                self.dirty = true;
                None
            }
            Action::HistoryTogglePin => {
                self.clamp_history();
                let target = self
                    .history_filtered()
                    .get(self.history_selected)
                    .map(|entry| (entry.sql.clone(), entry.connection.clone()));
                if let Some((sql, connection)) = target {
                    if let Some(pinned) = self.history.toggle_pin(&sql, &connection) {
                        self.status_message = if pinned {
                            "pinned query".into()
                        } else {
                            "unpinned query".into()
                        };
                        if let Some(path) = &self.history_path
                            && let Err(error) = self.history.rewrite(path)
                        {
                            self.status_message =
                                format!("{} · history save failed: {error}", self.status_message);
                        }
                    }
                } else {
                    self.status_message = "no history entry".into();
                }
                self.dirty = true;
                None
            }
            Action::HistoryCopy => {
                self.clamp_history();
                let sql = self
                    .history_filtered()
                    .get(self.history_selected)
                    .map(|entry| entry.sql.clone());
                match sql {
                    Some(sql) => {
                        self.copy_out(sql, "copied SQL");
                    }
                    None => self.status_message = "no history entry".into(),
                }
                self.dirty = true;
                None
            }
            Action::HistoryOpen => {
                self.clamp_history();
                let sql = self
                    .history_filtered()
                    .get(self.history_selected)
                    .map(|entry| entry.sql.clone());
                if let Some(sql) = sql {
                    self.history_filtering = false;
                    self.insert_text(&sql);
                    self.page = Page::Sql;
                    self.focus = Pane::Editor;
                    self.status_message = "opened in editor".into();
                }
                self.dirty = true;
                None
            }
            Action::HistoryFilterStart => {
                self.history_filtering = true;
                self.history_query.clear();
                self.history_selected = 0;
                self.history_top = 0;
                self.dirty = true;
                None
            }
            Action::HistoryFilterChar(ch) => {
                if self.history_filtering {
                    self.history_query.push(ch);
                    self.history_selected = 0;
                    self.history_top = 0;
                    self.dirty = true;
                }
                None
            }
            Action::HistoryFilterBackspace => {
                if self.history_filtering {
                    self.history_query.pop();
                    self.history_selected = 0;
                    self.history_top = 0;
                    self.dirty = true;
                }
                None
            }
            Action::HistoryFilterSubmit => {
                self.history_filtering = false;
                self.dirty = true;
                None
            }
            Action::HistoryFilterCancel => {
                self.history_filtering = false;
                self.history_query.clear();
                self.history_selected = 0;
                self.history_top = 0;
                self.dirty = true;
                None
            }
            Action::SettingsMove(down) => {
                let count = pgx_ui::pages::SETTING_COUNT;
                self.settings_selected = if down {
                    (self.settings_selected + 1).min(count - 1)
                } else {
                    self.settings_selected.saturating_sub(1)
                };
                self.dirty = true;
                None
            }
            Action::SettingsSelect(index) => {
                self.settings_selected = index.min(pgx_ui::pages::SETTING_COUNT - 1);
                self.dirty = true;
                None
            }
            Action::SettingsToggle => {
                self.toggle_settings_row();
                self.dirty = true;
                None
            }
            Action::SettingsAdjust(delta) => {
                match self.settings_selected {
                    1 => {
                        self.layout.tree_width = (self.layout.tree_width + delta as f32 * 0.02)
                            .clamp(
                                pgx_ui::layout::TREE_WIDTH_MIN,
                                pgx_ui::layout::TREE_WIDTH_MAX,
                            );
                        self.status_message = format!(
                            "sidebar width: {}%",
                            (self.layout.tree_width * 100.0) as u16
                        );
                    }
                    2 => {
                        self.layout.editor_height =
                            (self.layout.editor_height + delta as f32 * 0.02).clamp(
                                pgx_ui::layout::EDITOR_HEIGHT_MIN,
                                pgx_ui::layout::EDITOR_HEIGHT_MAX,
                            );
                        self.status_message = format!(
                            "editor width: {}%",
                            (self.layout.editor_height * 100.0) as u16
                        );
                    }
                    _ => self.toggle_settings_row(),
                }
                if matches!(self.settings_selected, 1 | 2) {
                    self.persist_settings();
                }
                self.dirty = true;
                None
            }
            other => Some(other),
        }
    }
}
