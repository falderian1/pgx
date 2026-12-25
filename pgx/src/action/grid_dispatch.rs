use super::*;

impl AppState {
    pub(super) fn reduce_grid_dispatch(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::GridMove { drow, dcol } => {
                self.grid.manual_scroll = false;
                self.grid.detail_scroll = 0;
                if self.results.len() > 1 && !self.grid.detail_mode {
                    if drow != 0 {
                        let rows = self.active_visible_rows();
                        if let Some(position) = rows.iter().position(|row| *row == self.grid.row) {
                            let next = if drow > 0 {
                                (position + 1).min(rows.len().saturating_sub(1))
                            } else {
                                position.saturating_sub(1)
                            };
                            if let Some(&row) = rows.get(next) {
                                self.grid.row = row;
                            }
                        } else if let Some(&row) = rows.first() {
                            self.grid.row = row;
                        }
                    }
                    if dcol != 0 {
                        let columns = self.first_set().map_or(0, |set| set.columns.len());
                        self.grid.col = (self.grid.col as i32 + dcol).max(0) as usize;
                        if columns > 0 {
                            self.grid.col = self.grid.col.min(columns - 1);
                        }
                    }
                    self.clamp_grid();
                    self.sync_combined_scroll();
                    self.dirty = true;
                } else {
                    if drow != 0 && self.grid.filter_only && !self.grid.query.trim().is_empty() {
                        if let Some(set) = self.first_set() {
                            let indices = pgx_ui::results::visible_row_indices(set, &self.grid);
                            if !indices.is_empty() {
                                let position = indices
                                    .iter()
                                    .position(|row| *row == self.grid.row)
                                    .unwrap_or_else(|| {
                                        indices
                                            .iter()
                                            .position(|row| *row > self.grid.row)
                                            .unwrap_or(indices.len().saturating_sub(1))
                                    });
                                let next = if drow > 0 {
                                    (position + 1).min(indices.len() - 1)
                                } else {
                                    position.saturating_sub(1)
                                };
                                self.grid.row = indices[next];
                            }
                        }
                    } else {
                        self.grid.row = (self.grid.row as i32 + drow).max(0) as usize;
                    }
                    self.grid.col = (self.grid.col as i32 + dcol).max(0) as usize;
                    self.clamp_grid();
                    self.dirty = true;
                }
                None
            }
            Action::GridGoto(end) => {
                self.grid.manual_scroll = false;
                if self.results.len() > 1 && !self.grid.detail_mode {
                    let rows = self.active_visible_rows();
                    if let Some(&row) = if end { rows.last() } else { rows.first() } {
                        self.grid.row = row;
                    }
                    self.clamp_grid();
                    self.sync_combined_scroll();
                } else if self.grid.filter_only && !self.grid.query.trim().is_empty() {
                    if let Some(set) = self.first_set() {
                        let indices = pgx_ui::results::visible_row_indices(set, &self.grid);
                        if let Some(row) = if end { indices.last() } else { indices.first() } {
                            self.grid.row = *row;
                        }
                    }
                } else {
                    let rows = self.first_set().map_or(0, |set| set.rows.len());
                    self.grid.row = if end { rows.saturating_sub(1) } else { 0 };
                }
                self.clamp_grid();
                self.dirty = true;
                None
            }
            Action::GridScroll(delta) => {
                if self.grid.inspecting || self.grid.expanded {
                    self.grid.detail_scroll =
                        (self.grid.detail_scroll as i32 + delta).max(0) as usize;
                } else if self.results.len() > 1 && !self.grid.detail_mode {
                    let total = pgx_ui::results::combined_line_count(&self.results, &self.grid);
                    let height = self.results_inner_height();
                    let max_scroll = total.saturating_sub(height) as i32;
                    let next = (self.grid.combined_scroll as i32 + delta).clamp(0, max_scroll);
                    self.grid.combined_scroll = next as usize;
                } else if let Some(set) = self.first_set() {
                    let indices = if self.grid.filter_only && !self.grid.query.trim().is_empty() {
                        Some(pgx_ui::results::visible_row_indices(set, &self.grid))
                    } else {
                        None
                    };
                    let rows = set.rows.len();
                    self.grid.manual_scroll = false;
                    if let Some(indices) = indices {
                        if !indices.is_empty() {
                            let position = indices
                                .iter()
                                .position(|row| *row == self.grid.row)
                                .unwrap_or(0) as i32;
                            let next =
                                (position + delta).clamp(0, indices.len() as i32 - 1) as usize;
                            self.grid.row = indices[next];
                        }
                    } else if rows > 0 {
                        let next = (self.grid.row as i32 + delta).clamp(0, rows as i32 - 1);
                        self.grid.row = next as usize;
                    }
                    self.clamp_grid();
                }
                self.dirty = true;
                None
            }
            Action::GridViewportScroll(delta) => {
                if self.grid.inspecting || self.grid.expanded {
                    self.grid.detail_scroll =
                        (self.grid.detail_scroll as i32 + delta).max(0) as usize;
                } else if self.results.len() > 1 && !self.grid.detail_mode {
                    let total = pgx_ui::results::combined_line_count(&self.results, &self.grid);
                    let height = self.results_inner_height();
                    let max_scroll = total.saturating_sub(height) as i32;
                    let next = (self.grid.combined_scroll as i32 + delta).clamp(0, max_scroll);
                    self.grid.combined_scroll = next as usize;
                } else if let Some(set) = self.first_set() {
                    if self.grid.filter_only && !self.grid.query.trim().is_empty() {
                        let indices = pgx_ui::results::visible_row_indices(set, &self.grid);
                        if !indices.is_empty() {
                            let visible = self.grid_clamp_height().saturating_sub(2).max(1);
                            let max_start = indices.len().saturating_sub(visible);
                            let current = indices
                                .iter()
                                .position(|row| *row >= self.grid.top)
                                .unwrap_or(indices.len().saturating_sub(1))
                                .min(max_start);
                            let next = (current as i32 + delta).clamp(0, max_start as i32) as usize;
                            self.grid.top = indices[next];
                            self.grid.manual_scroll = true;
                        }
                    } else {
                        let rows = set.rows.len();
                        self.grid.scroll_view(rows, self.grid_clamp_height(), delta);
                    }
                }
                self.dirty = true;
                None
            }
            Action::GridToggleCollapse => {
                let index = self.result_index;
                if self.grid.collapsed_sets.contains(&index) {
                    self.grid.collapsed_sets.remove(&index);
                    self.status_message = format!("result {} unfolded", index + 1);
                } else {
                    self.grid.collapsed_sets.insert(index);
                    self.status_message = format!("result {} folded", index + 1);
                }
                self.clamp_grid();
                self.dirty = true;
                None
            }
            Action::GridColumn(end) => {
                let columns = self.first_set().map_or(0, |set| set.columns.len());
                let target = if end {
                    (0..columns)
                        .rev()
                        .find(|column| !self.grid.hidden_columns.contains(column))
                } else {
                    (0..columns).find(|column| !self.grid.hidden_columns.contains(column))
                };
                self.grid.col =
                    target.unwrap_or_else(|| if end { columns.saturating_sub(1) } else { 0 });
                self.dirty = true;
                None
            }
            Action::GridSort => {
                let columns = self.first_set().map_or(0, |set| set.columns.len());
                if columns > 0 {
                    let descending = self
                        .grid
                        .sort
                        .is_some_and(|(column, desc)| column == self.grid.col && desc);
                    self.grid.sort = Some((self.grid.col, !descending));
                    let index = self.result_index;
                    if let Some(set) = self.results.get_mut(index) {
                        if self.grid.original_rows.is_none() {
                            self.grid.original_rows = Some(set.rows.clone());
                        } else if let Some(original) = self.grid.original_rows.as_ref() {
                            set.rows.clone_from(original);
                        }
                        grid::sort_rows(&mut set.rows, self.grid.col, !descending);
                    }
                    self.status_message = "sorted".into();
                    self.dirty = true;
                }
                None
            }
            Action::GridSortColumn(col) => {
                let columns = self.first_set().map_or(0, |set| set.columns.len());
                if col < columns {
                    self.grid.col = col;
                    self.reduce(Action::GridSort);
                }
                None
            }
            Action::GridSortReset => {
                if let Some(rows) = self.grid.original_rows.take() {
                    if let Some(set) = self.results.get_mut(self.result_index) {
                        set.rows = rows;
                    }
                    self.grid.sort = None;
                    self.status_message = "original order restored".into();
                } else {
                    self.status_message = "not sorted".into();
                }
                self.clamp_grid();
                self.dirty = true;
                None
            }
            Action::GridPrefix => {
                self.grid_prefix = !self.grid_prefix;
                self.dirty = true;
                None
            }
            Action::GridSearchStart => {
                self.grid_searching = true;
                self.grid.query.clear();
                self.dirty = true;
                None
            }
            Action::GridSearchChar(ch) => {
                if self.grid_searching {
                    self.grid.query.push(ch);
                    self.dirty = true;
                }
                None
            }
            Action::GridSearchBackspace => {
                if self.grid_searching {
                    self.grid.query.pop();
                    self.dirty = true;
                }
                None
            }
            Action::GridSearchSubmit => {
                self.grid_searching = false;
                let matches = self
                    .first_set()
                    .map(|set| grid::matching_rows(&set.rows, &self.grid.query))
                    .unwrap_or_default();
                if let Some(first) = matches.first() {
                    self.grid.row = *first;
                    self.clamp_grid();
                }
                self.status_message = format!("{} matches", matches.len());
                self.dirty = true;
                None
            }
            Action::GridNextMatch(forward) => {
                let matches = self
                    .first_set()
                    .map(|set| grid::matching_rows(&set.rows, &self.grid.query))
                    .unwrap_or_default();
                if matches.is_empty() {
                    self.status_message = "no matches".into();
                    self.dirty = true;
                    return None;
                }
                let current = self.grid.row;
                let target = if forward {
                    matches
                        .iter()
                        .find(|row| **row > current)
                        .copied()
                        .unwrap_or(matches[0])
                } else {
                    matches
                        .iter()
                        .rev()
                        .find(|row| **row < current)
                        .copied()
                        .unwrap_or(*matches.last().expect("non-empty"))
                };
                self.grid.row = target;
                self.clamp_grid();
                self.status_message = format!(
                    "match {} of {}",
                    { matches.iter().position(|row| *row == target).unwrap_or(0) + 1 },
                    matches.len()
                );
                self.dirty = true;
                None
            }
            Action::GridRangeToggle => {
                if self.grid.selection_anchor.is_some() {
                    self.grid.selection_anchor = None;
                    self.status_message = "range cleared".into();
                } else {
                    self.grid.selection_anchor = Some((self.grid.row, self.grid.col));
                    self.status_message =
                        "range started — move cursor, y copies TSV, v/Esc clears".into();
                }
                self.dirty = true;
                None
            }
            Action::DataInsertRow => {
                if self.read_only {
                    self.status_message = "read-only: inline editing disabled".into();
                } else {
                    self.mode = Mode::Command;
                    self.command = "insert-row ".into();
                    self.status_message =
                        "insert row: column=value pairs · Enter stage · Esc cancel".into();
                }
                self.dirty = true;
                None
            }
            Action::DataDuplicateRow => {
                if self.read_only {
                    self.status_message = "read-only: inline editing disabled".into();
                } else if let Some(set) = self.first_set()
                    && let Some(row) = set.rows.get(self.grid.row)
                {
                    let pairs: Vec<String> = set
                        .columns
                        .iter()
                        .zip(row.iter())
                        .map(|(column, value)| match value {
                            Some(value) => format!(
                                "{column}=\"{}\"",
                                value
                                    .replace('\\', "\\\\")
                                    .replace('"', "\\\"")
                                    .replace('\n', "\\n")
                            ),
                            None => format!("{column}=NULL"),
                        })
                        .collect();
                    self.mode = Mode::Command;
                    self.command = format!("insert-row {}", pairs.join(" "));
                    self.status_message =
                        "duplicate row staged in command line · edit values · Enter".into();
                }
                self.dirty = true;
                None
            }
            Action::GridCancel => {
                if self.grid.selection_anchor.take().is_some() {
                    self.status_message = "range cleared".into();
                    self.dirty = true;
                    return None;
                }
                self.grid_searching = false;
                self.grid_prefix = false;
                self.grid.inspecting = false;
                self.grid.query.clear();
                self.dirty = true;
                None
            }
            Action::GridToggleExpanded => {
                if self.first_set().is_none() {
                    self.status_message = "no results yet — run a query first".into();
                } else {
                    self.grid.expanded = !self.grid.expanded;
                    self.expanded_mode = self.grid.expanded;
                    self.grid.inspecting = false;
                }
                self.dirty = true;
                None
            }
            Action::GridToggleFreeze => {
                if self.first_set().is_none() {
                    self.status_message = "no results yet — run a query first".into();
                } else {
                    self.grid.frozen = !self.grid.frozen;
                }
                self.dirty = true;
                None
            }
            Action::GridToggleFilterOnly => {
                self.grid.filter_only = !self.grid.filter_only;
                self.status_message = if self.grid.filter_only {
                    if self.grid.query.trim().is_empty() {
                        "row filter: on — use / to match rows".into()
                    } else {
                        "row filter: on".into()
                    }
                } else {
                    "row filter: off".into()
                };
                self.clamp_grid();
                self.dirty = true;
                None
            }
            Action::GridToggleRowNumbers => {
                self.grid.show_rownums = !self.grid.show_rownums;
                self.status_message = format!(
                    "row numbers: {}",
                    if self.grid.show_rownums { "on" } else { "off" }
                );
                self.persist_settings();
                self.dirty = true;
                None
            }
            Action::GridDragStart(col) => {
                self.grid_drag_col = Some(col);
                self.grid_drag_origin = None;
                self.dirty = true;
                None
            }
            Action::GridDragAnchor(x) => {
                if let Some(col) = self.grid_drag_col {
                    let width = self.grid.widths.get(col).copied().unwrap_or(14);
                    self.grid_drag_origin = Some((x, width.min(80) as u16));
                }
                None
            }
            Action::GridDragEnd => {
                self.grid_drag_origin = None;
                if self.grid_drag_col.take().is_some() {
                    self.remember_grid_widths();
                }
                self.dirty = true;
                None
            }
            Action::GridAutoFitColumn(col) => {
                if let Some(set) = self.first_set().filter(|set| col < set.columns.len()) {
                    let width = pgx_ui::results::fitted_column_width(set, col);
                    self.grid.ensure_widths(set.columns.len());
                    if let Some(slot) = self.grid.widths.get_mut(col) {
                        *slot = width;
                    }
                    self.remember_grid_widths();
                    self.status_message = format!("column {} width {}", col + 1, width);
                    self.dirty = true;
                }
                None
            }
            Action::GridPointer { row, col } => {
                self.grid.manual_scroll = false;
                self.grid.row = row;
                self.grid.col = col;
                self.grid.detail_scroll = 0;
                self.clamp_grid();
                self.sync_combined_scroll();
                self.dirty = true;
                None
            }
            Action::GridSetPointer { set, row, col } => {
                if set < self.results.len() {
                    if set != self.result_index {
                        self.result_index = set;
                        self.grid.sort = None;
                        self.grid.original_rows = None;
                    }
                    self.grid.manual_scroll = false;
                    self.grid.row = row;
                    self.grid.col = col;
                    self.grid.detail_scroll = 0;
                    self.clamp_grid();
                    self.sync_combined_scroll();
                    self.dirty = true;
                }
                None
            }
            Action::GridResize { col, delta } => {
                if let Some(width) = self.grid.widths.get_mut(col) {
                    *width = (*width as i32 + delta as i32).clamp(6, 80) as usize;
                    self.remember_grid_widths();
                    self.dirty = true;
                }
                None
            }
            Action::PickerOpenColumns => {
                self.open_column_picker();
                None
            }
            Action::PickerOpenPlans => {
                self.open_plans_picker();
                None
            }
            Action::PickerOpenPinned => {
                self.open_pinned_picker();
                None
            }
            Action::PickerOpenThemes => {
                self.open_themes_picker();
                None
            }
            Action::PickerOpenDesigns => {
                self.open_designs_picker();
                None
            }
            Action::PickerOpenRecentFiles => {
                self.open_recent_files_picker();
                None
            }
            Action::PickerOpenStartup => {
                self.open_startup_picker();
                None
            }
            Action::GridPinResult => {
                self.pin_current_result();
                None
            }
            Action::DataEditCell => {
                self.begin_data_edit();
                None
            }
            Action::DataDeleteRow => {
                self.delete_selected_row();
                None
            }
            Action::DataEditCommit => {
                self.commit_data_edits();
                None
            }
            Action::DataEditRollback => {
                self.rollback_data_edits();
                None
            }
            Action::ComparePlans => {
                self.compare_plans();
                None
            }
            Action::ShowLineage => {
                self.show_lineage();
                None
            }
            Action::GridCopyCell => {
                if let Some((r0, r1, c0, c1)) = self.grid.selection_range() {
                    let copied = self.first_set().map(|set| {
                        let last_row = r1.min(set.rows.len().saturating_sub(1));
                        let last_col = c1.min(set.columns.len().saturating_sub(1));
                        let mut lines = Vec::new();
                        for row in r0..=last_row {
                            let Some(values) = set.rows.get(row) else {
                                continue;
                            };
                            let cells: Vec<String> = (c0..=last_col)
                                .map(|col| {
                                    values
                                        .get(col)
                                        .cloned()
                                        .flatten()
                                        .unwrap_or_else(|| self.grid.null_text.clone())
                                })
                                .collect();
                            lines.push(cells.join("\t"));
                        }
                        let rows = lines.len();
                        let cols = if rows == 0 {
                            0
                        } else {
                            last_col.saturating_sub(c0) + 1
                        };
                        (lines.join("\n"), rows, cols)
                    });
                    if let Some((text, rows, cols)) = copied {
                        self.copy_out(text, &format!("{rows}×{cols} selection copied"));
                    }
                    self.dirty = true;
                    return None;
                }
                let copied = self.first_set().and_then(|set| {
                    let row = set.rows.get(self.grid.row)?;
                    let cell = row.get(self.grid.col)?;
                    Some(match cell {
                        Some(value) => (value.clone(), "cell copied"),
                        None => (self.grid.null_text.clone(), "NULL cell"),
                    })
                });
                if let Some((text, message)) = copied {
                    self.copy_out(text, message);
                    self.dirty = true;
                }
                None
            }
            Action::GridCopyRow => {
                let copied = self
                    .first_set()
                    .filter(|set| !set.rows.is_empty())
                    .map(|set| {
                        let row = &set.rows[self.grid.row.min(set.rows.len() - 1)];
                        row.iter()
                            .map(|value| value.clone().unwrap_or_else(|| "null".into()))
                            .collect::<Vec<_>>()
                            .join(",")
                    });
                if let Some(joined) = copied {
                    self.copy_out(joined, "row copied");
                } else {
                    self.status_message = "no row to copy".into();
                }
                self.dirty = true;
                None
            }
            Action::GridCopyFormat(format) => {
                let text = self.first_set().map(|set| {
                    if format == pgx_db::export::Format::Sql {
                        let table = self.clipboard_table_name();
                        let mut out = Vec::new();
                        match pgx_db::export::write_inserts_as(&mut out, &table, set) {
                            Ok(()) => Ok(String::from_utf8_lossy(&out).into_owned()),
                            Err(error) => Err(format!("copy failed: {error}")),
                        }
                    } else {
                        Ok(pgx_db::export::format_set(set, format))
                    }
                });
                match text {
                    Some(Ok(text)) => {
                        let message = format!("copied as {}", format.label());
                        self.copy_out(text, &message);
                    }
                    Some(Err(error)) => self.status_message = error,
                    None => self.status_message = "nothing to copy".into(),
                }
                self.dirty = true;
                None
            }
            Action::GridInspect(open) => {
                self.grid.inspecting = open;
                if open {
                    self.grid.detail_scroll = 0;
                }
                self.dirty = true;
                None
            }
            Action::GridExport(format) => {
                let path = format!("export.{}", format.extension());
                self.start_export(format, path);
                None
            }
            Action::ExportTo(format, path) => {
                self.start_export(format, path);
                None
            }
            Action::ResultMove(delta) => {
                let count = self.results.len();
                if count > 1 {
                    let current = self.result_index.min(count - 1) as i32;
                    let next = (current + delta).rem_euclid(count as i32) as usize;
                    if next != self.result_index {
                        self.result_index = next;
                        let rows = self.active_visible_rows();
                        self.grid.row = rows.first().copied().unwrap_or(0);
                        self.grid.top = 0;
                        self.grid.col = 0;
                        self.grid.sort = None;
                        self.grid.original_rows = None;
                        self.clamp_grid();
                        let blocks = pgx_ui::results::combined_blocks(&self.results, &self.grid);
                        if let Some(block) = blocks.get(next) {
                            self.grid.combined_scroll = block.start;
                        }
                        self.sync_combined_scroll();
                        self.status_message = format!("result {}/{}", next + 1, count);
                    }
                } else {
                    self.status_message = "only one result set".into();
                }
                self.dirty = true;
                None
            }
            other => Some(other),
        }
    }
}
