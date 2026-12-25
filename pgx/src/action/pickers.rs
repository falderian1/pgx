use super::*;

impl AppState {
    pub(super) fn open_column_picker(&mut self) {
        let Some(set) = self.first_set() else {
            self.status_message = "no results yet — run a query first".into();
            return;
        };
        let columns: Vec<String> = set.columns.clone();
        let items: Vec<PickerItem> = columns
            .iter()
            .enumerate()
            .map(|(index, column)| PickerItem {
                label: format!(
                    "{} {column}",
                    if self.grid.hidden_columns.contains(&index) {
                        "[ ]"
                    } else {
                        "[x]"
                    }
                ),
                value: index.to_string(),
                preview: format!("toggle column {column} visibility"),
                hint: "Space".into(),
            })
            .collect();
        self.picker.set_items(items, "columns");
        if let Some(position) = self
            .picker
            .items
            .iter()
            .position(|item| item.value == self.grid.col.to_string())
        {
            self.picker.selected = position;
        }
        self.picker.open = true;
        self.picker_mode = PickerMode::Columns;
        self.dirty = true;
    }

    pub(super) fn open_plans_picker(&mut self) {
        if self.saved_plans.is_empty() {
            self.status_message = "no saved plans — run EXPLAIN (ANALYZE) first".into();
            self.dirty = true;
            return;
        }
        let items: Vec<PickerItem> = self
            .saved_plans
            .iter()
            .enumerate()
            .rev()
            .map(|(index, plan)| PickerItem {
                label: format!(
                    "plan {} · {}",
                    index + 1,
                    plan.sql.chars().take(50).collect::<String>()
                ),
                value: index.to_string(),
                preview: format!(
                    "{} · {} lines · {}",
                    plan.sql.chars().take(80).collect::<String>(),
                    plan.text.lines().count(),
                    plan.at
                ),
                hint: "Enter".into(),
            })
            .collect();
        self.picker.set_items(items, "query plans");
        self.picker.open = true;
        self.picker_mode = PickerMode::Plans;
        self.dirty = true;
    }

    pub(super) fn open_plan(&mut self, plan: &SavedPlan) {
        if crate::guard::is_explain(&plan.sql) && plan.text.contains("cost=") {
            let mut set = ResultSet::new("EXPLAIN".into(), std::time::Duration::ZERO);
            set.columns = vec!["QUERY PLAN".into()];
            set.rows = plan
                .text
                .lines()
                .map(|line| vec![Some(line.to_owned())])
                .collect();
            self.results = vec![set];
            self.result_index = 0;
            self.result_sql = Some(plan.sql.clone());
            self.grid.row = 0;
            self.grid.col = 0;
            self.grid.top = 0;
            self.grid.inspecting = true;
            self.grid.detail_mode = false;
            self.grid.expanded = false;
            self.page = Page::Sql;
            self.status_message = "plan loaded — j/k scroll · Esc close".into();
        } else {
            self.pager.open(&plan.text);
            self.status_message = "plan loaded".into();
        }
        self.dirty = true;
    }

    pub(super) fn open_pinned_picker(&mut self) {
        if self.pinned_results.is_empty() {
            self.status_message = "no pinned results — press p in results to pin".into();
            self.dirty = true;
            return;
        }
        let items: Vec<PickerItem> = self
            .pinned_results
            .iter()
            .enumerate()
            .rev()
            .map(|(index, pinned)| PickerItem {
                label: pinned.name.clone(),
                value: index.to_string(),
                preview: pinned
                    .result_sql
                    .clone()
                    .unwrap_or_else(|| "snapshot".into()),
                hint: "Enter".into(),
            })
            .collect();
        self.picker.set_items(items, "pinned results");
        self.picker.open = true;
        self.picker_mode = PickerMode::PinnedResults;
        self.dirty = true;
    }

    pub(super) fn open_themes_picker(&mut self) {
        let mut names: Vec<&str> = pgx_ui::theme::BUILTIN_THEMES.to_vec();
        if self.custom_theme.is_some() {
            names.push("custom");
        }
        let items: Vec<PickerItem> = names
            .iter()
            .map(|name| PickerItem {
                label: (*name).to_owned(),
                value: (*name).to_owned(),
                preview: format!("live preview · Enter apply · Esc cancel ({name})"),
                hint: "Enter".into(),
            })
            .collect();
        self.design_preview_original = None;
        self.theme_preview_original = Some(self.theme_name.clone());
        self.picker.set_items(items, "themes");
        if let Some(position) = self
            .picker
            .items
            .iter()
            .position(|item| item.value == self.theme_name)
        {
            self.picker.selected = position;
        }
        self.picker.open = true;
        self.picker_mode = PickerMode::Themes;
        self.dirty = true;
    }

    pub(super) fn open_designs_picker(&mut self) {
        let items: Vec<PickerItem> = pgx_ui::design::DESIGNS
            .iter()
            .map(|design| PickerItem {
                label: design.label.to_owned(),
                value: design.name.to_owned(),
                preview: format!(
                    "{} · {} chrome · sidebar {:.0}% · editor {:.0}% · zebra {} · row numbers {} · {} · {}",
                    design.summary,
                    design.chrome,
                    design.tree_width * 100.0,
                    design.editor_height * 100.0,
                    if design.zebra { "on" } else { "off" },
                    if design.row_numbers { "on" } else { "off" },
                    if design.compact {
                        "compact hints off"
                    } else {
                        "hint bar on"
                    },
                    if design.casual {
                        "casual editing"
                    } else {
                        "Helix Normal mode"
                    }
                ),
                hint: "Enter".into(),
            })
            .collect();
        self.theme_preview_original = None;
        self.design_preview_original = Some(crate::action::DesignPreviewOriginal {
            theme: self.theme.clone(),
            theme_name: self.theme_name.clone(),
            tree_width: self.layout.tree_width,
            editor_height: self.layout.editor_height,
            maximized: self.layout.maximized,
            compact: self.layout.compact,
            zebra: self.grid.zebra,
            show_rownums: self.grid.show_rownums,
            casual_editing: self.casual_editing,
        });
        self.picker.set_items(items, "designs");
        let active = pgx_ui::design::active(
            &self.theme_name,
            &self.layout,
            self.grid.zebra,
            self.grid.show_rownums,
            self.casual_editing,
        )
        .map(|design| design.name);
        if let Some(position) =
            active.and_then(|name| self.picker.items.iter().position(|item| item.value == name))
        {
            self.picker.selected = position;
        }
        self.picker.open = true;
        self.picker_mode = PickerMode::Designs;
        self.dirty = true;
    }

    pub(super) fn open_recent_files_picker(&mut self) {
        let items: Vec<PickerItem> = self
            .recent_files
            .iter()
            .map(|path| {
                let label = std::path::Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_owned();
                PickerItem {
                    label,
                    value: path.clone(),
                    preview: path.clone(),
                    hint: "Enter".into(),
                }
            })
            .collect();
        if items.is_empty() {
            self.status_message = "no recent files — :open <path>".into();
            self.dirty = true;
            return;
        }
        self.picker.set_items(items, "recent files");
        self.picker.open = true;
        self.picker_mode = PickerMode::RecentFiles;
        self.dirty = true;
    }

    pub(super) fn open_startup_picker(&mut self) {
        if self.connections.is_empty() {
            return;
        }
        let items: Vec<PickerItem> = self
            .connections
            .entries()
            .iter()
            .map(|entry| {
                let last = self.last_connection.as_deref() == Some(entry.name.as_str());
                PickerItem {
                    label: if last {
                        format!("{} ★", entry.name)
                    } else {
                        entry.name.clone()
                    },
                    value: entry.name.clone(),
                    preview: format!(
                        "{}@{}:{}/{} · {}",
                        entry.user,
                        entry.host,
                        entry.port,
                        entry.dbname,
                        if last { "last used" } else { "saved" }
                    ),
                    hint: "Enter".into(),
                }
            })
            .collect();
        self.picker.set_items(items, "recent connections");
        if let Some(last) = self.last_connection.as_deref()
            && let Some(position) = self.picker.items.iter().position(|item| item.value == last)
        {
            self.picker.selected = position;
        }
        self.picker.open = true;
        self.picker_mode = PickerMode::Connections;
        self.status_message = "choose a connection".into();
        self.dirty = true;
    }

    pub(super) fn pin_current_result(&mut self) {
        if self.results.is_empty() {
            self.status_message = "no results to pin".into();
            self.dirty = true;
            return;
        }
        let index = self.pinned_results.len() + 1;
        let name = match self.result_sql.as_deref() {
            Some(sql) => {
                let one_line: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
                let short: String = one_line.chars().take(32).collect();
                if short.is_empty() {
                    format!("result {index}")
                } else {
                    short
                }
            }
            None => format!("result {index}"),
        };
        self.pinned_results.push(PinnedResult {
            name: name.clone(),
            sets: self.results.clone(),
            result_sql: self.result_sql.clone(),
        });
        self.status_message = format!("pinned {name} ({} pinned)", self.pinned_results.len());
        self.toasts.show("result pinned", 15);
        self.dirty = true;
    }

    pub(super) fn begin_data_edit(&mut self) {
        if self.read_only {
            self.status_message = "read-only: inline editing disabled".into();
            self.dirty = true;
            return;
        }
        let Some(set) = self.first_set() else {
            self.status_message = "no results to edit".into();
            self.dirty = true;
            return;
        };
        let Some(row) = set.rows.get(self.grid.row) else {
            self.status_message = "no row selected".into();
            self.dirty = true;
            return;
        };
        let Some(column) = set.columns.get(self.grid.col).cloned() else {
            self.status_message = "no column selected".into();
            self.dirty = true;
            return;
        };
        let table = self.clipboard_table_name();
        if table == "result" {
            self.status_message = "cannot infer table — run SELECT ... FROM table".into();
            self.dirty = true;
            return;
        }
        let key_column = set
            .columns
            .first()
            .cloned()
            .unwrap_or_else(|| column.clone());
        let key_value = row.first().cloned().flatten();
        self.data_edit_prompt = Some(DataEditPrompt {
            row: self.grid.row,
            col: self.grid.col,
            table,
            column: column.clone(),
            key_column,
            key_value,
        });
        self.command.clear();
        self.mode = Mode::Command;
        self.status_message = format!("edit {column}: ");
        self.dirty = true;
    }

    pub(super) fn submit_data_edit_prompt(&mut self) {
        let raw = std::mem::take(&mut self.command);
        let Some(prompt) = self.data_edit_prompt.take() else {
            return;
        };
        let new_value = if raw.is_empty() { None } else { Some(raw) };
        let set_expr = match &new_value {
            Some(value) => format!(
                "{} = {}",
                quote_identifier(&prompt.column),
                sql_literal(value)
            ),
            None => format!("{} = NULL", quote_identifier(&prompt.column)),
        };
        let where_expr = match &prompt.key_value {
            Some(value) => format!(
                "{} = {}",
                quote_identifier(&prompt.key_column),
                sql_literal(value)
            ),
            None => format!("{} IS NULL", quote_identifier(&prompt.key_column)),
        };
        let sql = format!(
            "UPDATE {} SET {set_expr} WHERE {where_expr}",
            quote_table_ref(&prompt.table)
        );
        let old = self
            .results
            .get(self.result_index)
            .and_then(|set| set.rows.get(prompt.row))
            .and_then(|row| row.get(prompt.col))
            .cloned()
            .flatten();
        if let Some(set) = self.results.get_mut(self.result_index)
            && let Some(row) = set.rows.get_mut(prompt.row)
            && let Some(cell) = row.get_mut(prompt.col)
        {
            *cell = new_value.clone();
        }
        self.data_edits.push(DataEdit {
            sql,
            row: prompt.row,
            col: prompt.col,
            old,
            new: new_value,
            removed_row: None,
        });
        self.mode = Mode::Normal;
        self.status_message = format!(
            "staged edit {} — :commit-edits applies · :edits preview · :rollback-edits cancels",
            self.data_edits.len()
        );
    }

    pub(super) fn delete_selected_row(&mut self) {
        if self.read_only {
            self.status_message = "read-only: inline editing disabled".into();
            self.dirty = true;
            return;
        }
        let table = self.clipboard_table_name();
        if table == "result" {
            self.status_message = "cannot infer table — run SELECT ... FROM table".into();
            self.dirty = true;
            return;
        }
        let Some(set) = self.first_set() else {
            return;
        };
        let Some(row) = set.rows.get(self.grid.row) else {
            return;
        };
        let Some(key_column) = set.columns.first().cloned() else {
            return;
        };
        let key_value = row.first().cloned().flatten();
        let where_expr = match &key_value {
            Some(value) => format!("{} = {}", quote_identifier(&key_column), sql_literal(value)),
            None => format!("{} IS NULL", quote_identifier(&key_column)),
        };
        let sql = format!("DELETE FROM {} WHERE {where_expr}", quote_table_ref(&table));
        let removed = if let Some(set) = self.results.get_mut(self.result_index) {
            if self.grid.row < set.rows.len() {
                Some(set.rows.remove(self.grid.row))
            } else {
                None
            }
        } else {
            None
        };
        if removed.is_none() {
            return;
        }
        self.data_edits.push(DataEdit {
            sql,
            row: self.grid.row,
            col: 0,
            old: None,
            new: None,
            removed_row: removed,
        });
        self.clamp_grid();
        self.status_message = format!(
            "staged row delete {} — :commit-edits applies · :rollback-edits cancels",
            self.data_edits.len()
        );
        self.dirty = true;
    }

    pub(super) fn rollback_data_edits(&mut self) {
        let edits: Vec<DataEdit> = std::mem::take(&mut self.data_edits);
        if edits.is_empty() {
            self.status_message = "no staged edits".into();
            self.dirty = true;
            return;
        }
        if let Some(set) = self.results.get_mut(self.result_index) {
            for edit in edits.into_iter().rev() {
                if let Some(row_data) = edit.removed_row {
                    let index = edit.row.min(set.rows.len());
                    set.rows.insert(index, row_data);
                } else if let Some(row) = set.rows.get_mut(edit.row)
                    && let Some(cell) = row.get_mut(edit.col)
                {
                    *cell = edit.old;
                }
            }
        }
        self.clamp_grid();
        self.status_message = "rolled back staged edits".into();
        self.dirty = true;
    }

    pub(super) fn commit_data_edits(&mut self) {
        if self.data_edits.is_empty() {
            self.status_message = "no staged edits".into();
            self.dirty = true;
            return;
        }
        if self.read_only {
            self.status_message = "read-only: inline editing disabled".into();
            self.dirty = true;
            return;
        }
        if self.running {
            self.status_message = "query already running — Ctrl-c cancels".into();
            self.dirty = true;
            return;
        }
        let mut sql = String::from("BEGIN;\n");
        for edit in &self.data_edits {
            sql.push_str(&edit.sql);
            sql.push_str(";\n");
        }
        sql.push_str("COMMIT;");
        let request = RunRequest { sql, start: 0 };
        self.pending_history = Some(request.clone());
        self.pending_run = Some(request);
        self.running = true;
        self.data_edit_commit_running = true;
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.status_message = format!("committing {} staged edits", self.data_edits.len());
        self.dirty = true;
    }

    pub(super) fn compare_plans(&mut self) {
        if self.saved_plans.len() < 2 {
            self.status_message =
                "need at least two saved plans (run EXPLAIN ANALYZE twice)".into();
            self.dirty = true;
            return;
        }
        let before = &self.saved_plans[self.saved_plans.len() - 2];
        let after = &self.saved_plans[self.saved_plans.len() - 1];
        let text = compare_plan_text(before, after);
        self.pager.open(&text);
        self.status_message = "plan comparison".into();
        self.dirty = true;
    }

    pub(super) fn compare_results(&mut self) {
        let Some(pinned) = self.pinned_results.last().cloned() else {
            self.status_message = "pin a result first (press p in results)".into();
            self.dirty = true;
            return;
        };
        let Some(current) = self.first_set() else {
            self.status_message = "no current results".into();
            self.dirty = true;
            return;
        };
        let Some(previous) = pinned.sets.first() else {
            self.status_message = "pinned result is empty".into();
            self.dirty = true;
            return;
        };
        let mut text = format!(
            "compare  pinned: {} ({} rows x {} cols)  |  current: {} rows x {} cols\n\n",
            pinned.name,
            previous.rows.len(),
            previous.columns.len(),
            current.rows.len(),
            current.columns.len(),
        );
        const CELL: usize = 34;
        let short = |value: &str, cap: usize| -> String {
            let flat: String = value
                .chars()
                .map(|ch| if ch == '\n' { ' ' } else { ch })
                .collect();
            if flat.chars().count() <= cap {
                flat
            } else {
                format!(
                    "{}…",
                    flat.chars().take(cap.saturating_sub(1)).collect::<String>()
                )
            }
        };
        let format_row = |row: &[Option<String>], cap: usize| -> String {
            row.iter()
                .map(|cell| short(cell.as_deref().unwrap_or("NULL"), cap))
                .collect::<Vec<_>>()
                .join(" | ")
        };
        if current.columns != previous.columns {
            text.push_str("~ columns differ\n");
            text.push_str(&format!("- pinned:  {}\n", previous.columns.join(", ")));
            text.push_str(&format!("+ current: {}\n", current.columns.join(", ")));
            text.push('\n');
        }
        text.push_str(&format!(
            "{:<6} {:<CELL$} │ current\n",
            "row",
            format!("pinned ({})", pinned.name)
        ));
        text.push_str(&format!("{:-<6}-{:-<CELL$}-┼{:-<CELL$}\n", "", "", ""));
        let common_rows = current.rows.len().min(previous.rows.len());
        let mut diffs = 0usize;
        for row in 0..common_rows {
            if current.rows[row] != previous.rows[row] {
                diffs += 1;
                if diffs <= 200 {
                    text.push_str(&format!(
                        "{:<6} -{:<CELL$} │ +{}\n",
                        row,
                        format_row(&previous.rows[row], 8),
                        format_row(&current.rows[row], 8),
                    ));
                }
            }
        }
        if current.rows.len() != previous.rows.len() {
            text.push_str(&format!(
                "~ row count differs by {}\n",
                current.rows.len() as i64 - previous.rows.len() as i64
            ));
        }
        if diffs == 0
            && current.columns == previous.columns
            && current.rows.len() == previous.rows.len()
        {
            text.push_str("\nresults are identical\n");
        } else {
            text.push_str(&format!(
                "\n{} differing rows (first 200 shown) — green/+ current, red/- pinned\n",
                diffs
            ));
        }
        self.pager.open(&text);
        self.status_message = "result comparison".into();
        self.dirty = true;
    }

    pub(super) fn show_lineage(&mut self) {
        let sql = self
            .result_sql
            .clone()
            .or_else(|| self.last_sql.clone())
            .unwrap_or_else(|| self.editor.buffer.text());
        if sql.trim().is_empty() {
            self.status_message = "no statement for lineage".into();
            self.dirty = true;
            return;
        }
        let (tables, columns) = lineage_of(&sql);
        let mut text = format!("statement: {}\n\n", sql.trim());
        text.push_str("tables:\n");
        if tables.is_empty() {
            text.push_str("  (none)\n");
        } else {
            for table in &tables {
                text.push_str(&format!("  • {table}\n"));
            }
        }
        text.push_str("\ncolumns:\n");
        if columns.is_empty() {
            text.push_str("  (none)\n");
        } else {
            for column in &columns {
                text.push_str(&format!("  • {column}\n"));
            }
        }
        self.pager.open(&text);
        self.status_message = "lineage".into();
        self.dirty = true;
    }
}
