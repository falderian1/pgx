//! Virtualized Fieldnote result grid with filtering, sorting, inspect, and editing hooks.

use crate::theme;
use eframe::egui::{self, Align, Align2, CornerRadius, FontId, Layout, Margin, RichText, Stroke};
use pgx_db::{grid, result::ResultSet};
use std::collections::HashSet;

const ROW_HEIGHT: f32 = 32.0;
const MAX_SAMPLE_ROWS: usize = 100;

#[derive(Debug, Clone)]
pub struct GridUiState {
    pub selected_cell: Option<(usize, usize)>,
    pub sort: Option<(usize, bool)>,
    pub query: String,
    pub filter_only: bool,
    pub expanded: bool,
    pub row_numbers: bool,
    pub zebra: bool,
    widths_cache: Option<(usize, usize, usize, Vec<f32>)>,
    pub hidden_columns: HashSet<usize>,
    pub frozen_cols: usize,
    pub explicit_widths: Vec<Option<f32>>,
    pub selection_anchor: Option<(usize, usize)>,
}

impl Default for GridUiState {
    fn default() -> Self {
        Self {
            selected_cell: None,
            sort: None,
            query: String::new(),
            filter_only: true,
            expanded: false,
            row_numbers: false,
            zebra: true,
            widths_cache: None,
            hidden_columns: HashSet::new(),
            frozen_cols: 0,
            explicit_widths: Vec::new(),
            selection_anchor: None,
        }
    }
}

impl GridUiState {
    pub fn clear_for_new_results(&mut self) {
        self.selected_cell = None;
        self.sort = None;
        self.query.clear();
        self.filter_only = true;
        self.expanded = false;
        self.widths_cache = None;
        self.selection_anchor = None;
        self.hidden_columns.clear();
        self.frozen_cols = 0;
        self.explicit_widths.clear();
    }

    pub fn invalidate_widths(&mut self) {
        self.widths_cache = None;
    }

    pub fn selection_range(&self) -> Option<(usize, usize, usize, usize)> {
        let (row, col) = self.selected_cell?;
        let (anchor_row, anchor_col) = self.selection_anchor?;
        Some((
            anchor_row.min(row),
            anchor_row.max(row),
            anchor_col.min(col),
            anchor_col.max(col),
        ))
    }

    pub fn selection_contains(&self, row: usize, col: usize) -> bool {
        self.selection_range()
            .is_some_and(|(r0, r1, c0, c1)| row >= r0 && row <= r1 && col >= c0 && col <= c1)
    }

    pub fn set_persisted_widths(&mut self, widths: &[f32]) {
        self.explicit_widths = widths.iter().map(|width| Some(*width)).collect();
        self.widths_cache = None;
    }

    pub fn explicit_width_values(&self) -> Vec<f32> {
        self.explicit_widths
            .iter()
            .map(|width| width.unwrap_or(0.0))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub enum GridAction {
    Inspect {
        row: usize,
        col: usize,
        value: String,
    },
    Edit {
        row: usize,
        col: usize,
    },
    DeleteRow {
        row: usize,
    },
    Pin,
    Pager,
    Export,
    CopyRow {
        row: usize,
    },
    Compare,
    Lineage,
    ExplainPlan,
    ToggleExpanded,
    CopyWizard,
    Run,
    SettingsChanged,
    Copied {
        message: String,
    },
    DuplicateRow {
        row: usize,
    },
    InsertRow,
}

#[allow(clippy::too_many_arguments)]
pub fn render(
    ui: &mut egui::Ui,
    results: &[ResultSet],
    active_result: &mut usize,
    state: &mut GridUiState,
    elapsed_ms: u128,
    error: Option<&str>,
    can_run: bool,
    ctx: &egui::Context,
) -> Option<GridAction> {
    let mut action: Option<GridAction> = None;
    egui::Frame::new()
        .fill(theme::surface())
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_height(40.0);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let tab_count = results.len().max(1);
                let mut switch_result: Option<usize> = None;
                for index in 0..tab_count {
                    let selected = index == *active_result;
                    let label = if tab_count == 1 {
                        "Rows".to_owned()
                    } else {
                        format!("Result {}", index + 1)
                    };
                    let count = results.get(index).map(|set| set.rows.len());
                    let tab = result_tab(ui, &label, count, selected);
                    if tab.clicked() && index < results.len() {
                        switch_result = Some(index);
                    }
                }
                if let Some(index) = switch_result {
                    *active_result = index;
                    state.selected_cell = None;
                    state.sort = None;
                }
                if results.get(*active_result).is_some() {
                    ui.add_space(2.0);
                    let (sep, _) =
                        ui.allocate_exact_size(egui::vec2(1.0, 20.0), egui::Sense::hover());
                    ui.painter().rect_filled(sep, 0.0, theme::line());
                    ui.add_space(2.0);
                    egui::Frame::new()
                        .fill(theme::canvas())
                        .stroke(Stroke::new(1.0, theme::line()))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                ui.label(RichText::new("⌕").size(12.5).color(theme::faint()));
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.query)
                                        .hint_text("Filter rows")
                                        .frame(egui::Frame::NONE)
                                        .desired_width(124.0)
                                        .font(egui::TextStyle::Body),
                                );
                                if !state.query.is_empty()
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("×").size(12.0).color(theme::faint()),
                                            )
                                            .frame(false),
                                        )
                                        .on_hover_text("Clear filter")
                                        .clicked()
                                {
                                    state.query.clear();
                                }
                            });
                        });
                    let (only_fg, only_fill, only_line) = if state.filter_only {
                        (theme::blue(), theme::blue_soft(), theme::blue())
                    } else {
                        (theme::muted(), theme::canvas(), theme::line())
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Only").size(11.0).color(only_fg))
                                .fill(only_fill)
                                .stroke(Stroke::new(1.0, only_line))
                                .corner_radius(CornerRadius::same(4)),
                        )
                        .on_hover_text("Show only matching rows (off: highlight matches)")
                        .clicked()
                    {
                        state.filter_only = !state.filter_only;
                    }
                    let (exp_fg, exp_fill, exp_line) = if state.expanded {
                        (theme::blue(), theme::blue_soft(), theme::blue())
                    } else {
                        (theme::muted(), theme::canvas(), theme::line())
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Expanded").size(11.0).color(exp_fg))
                                .fill(exp_fill)
                                .stroke(Stroke::new(1.0, exp_line))
                                .corner_radius(CornerRadius::same(4)),
                        )
                        .on_hover_text("Show each row as a vertical list of fields")
                        .clicked()
                    {
                        state.expanded = !state.expanded;
                        action = Some(GridAction::ToggleExpanded);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if let Some(set) = results.get(*active_result) {
                            let columns = set.columns.clone();
                            ui.menu_button(
                                RichText::new("Columns ⌄").size(11.5).color(theme::muted()),
                                |ui| {
                                    ui.set_min_width(200.0);
                                    ui.label(
                                        RichText::new("Visibility")
                                            .size(10.0)
                                            .color(theme::faint()),
                                    );
                                    let mut changed = false;
                                    for (index, name) in columns.iter().enumerate() {
                                        let mut shown = !state.hidden_columns.contains(&index);
                                        if ui.checkbox(&mut shown, name).changed() {
                                            if shown {
                                                state.hidden_columns.remove(&index);
                                            } else if state.hidden_columns.len() + 1 < columns.len()
                                            {
                                                state.hidden_columns.insert(index);
                                            }
                                            changed = true;
                                        }
                                    }
                                    ui.separator();
                                    ui.label(
                                        RichText::new("Freeze first columns")
                                            .size(10.0)
                                            .color(theme::faint()),
                                    );
                                    let mut freeze = state.frozen_cols;
                                    if ui
                                        .add(egui::Slider::new(
                                            &mut freeze,
                                            0..=columns.len().min(4),
                                        ))
                                        .changed()
                                    {
                                        state.frozen_cols = freeze;
                                        changed = true;
                                    }
                                    if ui.button("Reset widths").clicked() {
                                        state.explicit_widths.clear();
                                        state.widths_cache = None;
                                        changed = true;
                                    }
                                    if changed {
                                        action = Some(GridAction::SettingsChanged);
                                    }
                                },
                            );
                        }
                        ui.menu_button(
                            RichText::new("More ⌄").size(11.5).color(theme::muted()),
                            |ui| {
                                ui.set_min_width(170.0);
                                if ui.button("Copy wizard…").clicked() {
                                    action = Some(GridAction::CopyWizard);
                                    ui.close();
                                }
                                if ui.button("Open text pager").clicked() {
                                    action = Some(GridAction::Pager);
                                    ui.close();
                                }
                            },
                        );
                        if grid_button(ui, "Export", true)
                            .on_hover_text("Export or copy results")
                            .clicked()
                        {
                            action = Some(GridAction::Export);
                        }
                        if grid_button(ui, "Lineage", false)
                            .on_hover_text("Show tables and columns referenced by the query")
                            .clicked()
                        {
                            action = Some(GridAction::Lineage);
                        }
                        if results.get(*active_result).is_some_and(|set| {
                            set.columns
                                .iter()
                                .any(|name| name.eq_ignore_ascii_case("QUERY PLAN"))
                        }) && grid_button(ui, "Plan", false)
                            .on_hover_text("Render interactive EXPLAIN plan")
                            .clicked()
                        {
                            action = Some(GridAction::ExplainPlan);
                        }
                        if grid_button(ui, "Compare", false)
                            .on_hover_text("Compare with the most recent pinned result")
                            .clicked()
                        {
                            action = Some(GridAction::Compare);
                        }
                        if grid_button(ui, "Pin", false)
                            .on_hover_text("Snapshot this result set")
                            .clicked()
                        {
                            action = Some(GridAction::Pin);
                        }
                    });
                }
            });
        });

    let order = results
        .get(*active_result)
        .map(|set| row_order(set, state))
        .unwrap_or_default();
    let mut copy_cell = false;
    let mut clear_selection = false;
    egui::Panel::bottom("results_footer")
        .exact_size(30.0)
        .frame(
            egui::Frame::new()
                .fill(theme::panel())
                .stroke(Stroke::new(1.0, theme::line_soft()))
                .inner_margin(Margin::symmetric(12, 4)),
        )
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if let Some(set) = results.get(*active_result) {
                    let shown = order.len();
                    let total = set.rows.len();
                    let mut summary = if shown == 0 {
                        "0 rows".to_owned()
                    } else if shown < total {
                        format!("rows 1–{shown} of {total}")
                    } else if total == 1 {
                        "1 row".to_owned()
                    } else {
                        format!("{total} rows")
                    };
                    if set.truncated {
                        summary.push_str(" · truncated");
                    }
                    ui.label(
                        RichText::new(summary)
                            .monospace()
                            .size(11.0)
                            .color(theme::muted()),
                    );
                    if elapsed_ms > 0 {
                        ui.label(
                            RichText::new(format!("{elapsed_ms} ms"))
                                .monospace()
                                .size(10.5)
                                .color(theme::faint()),
                        );
                    }
                    if !set.command_tag.trim().is_empty() {
                        ui.label(
                            RichText::new(&set.command_tag)
                                .monospace()
                                .size(10.5)
                                .color(theme::faint()),
                        );
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if let Some((row, col)) = state.selected_cell {
                        if footer_button(ui, "Clear", theme::muted()).clicked() {
                            clear_selection = true;
                        }
                        if state.selection_anchor.is_some()
                            && footer_button(ui, "Copy selection", theme::blue()).clicked()
                            && let Some(set) = results.get(*active_result)
                            && let Some((r0, r1, c0, c1)) = state.selection_range()
                        {
                            let mut lines = Vec::new();
                            for r in r0..=r1.min(set.rows.len().saturating_sub(1)) {
                                let Some(row_data) = set.rows.get(r) else {
                                    continue;
                                };
                                let cells: Vec<String> = (c0..=c1
                                    .min(set.columns.len().saturating_sub(1)))
                                    .map(|color| {
                                        row_data
                                            .get(color)
                                            .cloned()
                                            .flatten()
                                            .unwrap_or_else(|| "null".into())
                                    })
                                    .collect();
                                lines.push(cells.join("\t"));
                            }
                            let rows = lines.len();
                            let cols = c1.saturating_sub(c0) + 1;
                            ctx.copy_text(lines.join("\n"));
                            action = Some(GridAction::Copied {
                                message: format!("{rows}×{cols} selection copied"),
                            });
                        }
                        if footer_button(ui, "Edit cell", theme::amber()).clicked() {
                            action = Some(GridAction::Edit { row, col });
                        }
                        if footer_button(ui, "Inspect", theme::teal()).clicked()
                            && let Some(value) = results
                                .get(*active_result)
                                .and_then(|set| set.rows.get(row))
                                .and_then(|row| row.get(col))
                                .and_then(|cell| cell.clone())
                        {
                            action = Some(GridAction::Inspect {
                                row,
                                col,
                                value: grid::pretty_cell(&value),
                            });
                        }
                        if footer_button(ui, "Copy cell", theme::blue()).clicked() {
                            copy_cell = true;
                        }
                    } else {
                        ui.label(
                            RichText::new(
                                "Click a cell · double-click inspects · right-click actions",
                            )
                            .monospace()
                            .size(10.5)
                            .color(theme::faint()),
                        );
                    }
                });
            });
        });
    if clear_selection {
        state.selected_cell = None;
        state.selection_anchor = None;
    }
    if copy_cell && let Some(set) = results.get(*active_result) {
        copy_selected(ctx, set, state.selected_cell);
    }

    if let Some(message) = error {
        egui::Frame::new()
            .outer_margin(Margin::symmetric(12, 8))
            .fill(theme::error_bg())
            .stroke(Stroke::new(1.0, theme::error_line()))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.label(
                    RichText::new("QUERY FAILED")
                        .size(10.0)
                        .strong()
                        .color(theme::red()),
                );
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(message)
                            .monospace()
                            .size(12.0)
                            .color(theme::red()),
                    )
                    .wrap(),
                );
                if let Some(hint) = pgx_db::error::suggestion(message) {
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(format!("Hint: {hint}"))
                            .size(11.5)
                            .color(theme::muted()),
                    );
                }
            });
    }

    let Some(set) = results.get(*active_result) else {
        if error.is_none() {
            ui.add_space(32.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("▦").size(24.0).color(theme::faint()));
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No results yet")
                        .size(14.0)
                        .strong()
                        .color(theme::ink()),
                );
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Run a statement to inspect rows, cells and structure.")
                        .size(12.0)
                        .color(theme::muted()),
                );
                ui.add_space(12.0);
                if can_run
                    && theme::primary_button(ui, "Run statement", true)
                        .on_hover_text("Run the statement under the cursor (Ctrl+Enter)")
                        .clicked()
                {
                    action = Some(GridAction::Run);
                }
                if !can_run {
                    ui.label(
                        RichText::new("Connect to a database to run queries.")
                            .size(11.5)
                            .color(theme::faint()),
                    );
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Ctrl+Enter")
                        .monospace()
                        .size(10.5)
                        .color(theme::faint()),
                );
            });
        }
        return action;
    };
    if set.columns.is_empty() {
        let tag = if set.command_tag.trim().is_empty() {
            "OK".to_owned()
        } else {
            set.command_tag.clone()
        };
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("✓").size(20.0).color(theme::teal()));
            ui.add_space(4.0);
            ui.label(
                RichText::new(tag)
                    .monospace()
                    .size(12.5)
                    .strong()
                    .color(theme::ink()),
            );
        });
        return action;
    }

    if state.expanded {
        egui::ScrollArea::both()
            .id_salt("results_expanded")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for &row_index in &order {
                    let Some(row) = set.rows.get(row_index) else {
                        continue;
                    };
                    let selected_row = state.selected_cell.is_some_and(|(r, _)| r == row_index);
                    let edit_col = state
                        .selected_cell
                        .filter(|(r, _)| *r == row_index)
                        .map(|(_, c)| c)
                        .unwrap_or(0);
                    egui::Frame::new()
                        .fill(if selected_row {
                            theme::blue_cell()
                        } else {
                            theme::surface()
                        })
                        .stroke(Stroke::new(0.5, theme::line_soft()))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("row {}", row_index + 1))
                                        .monospace()
                                        .size(10.0)
                                        .color(theme::faint()),
                                );
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("edit").size(9.5).color(theme::amber()),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    action = Some(GridAction::Edit {
                                        row: row_index,
                                        col: edit_col,
                                    });
                                }
                            });
                            for (col, name) in set.columns.iter().enumerate() {
                                let value = row
                                    .get(col)
                                    .and_then(|cell| cell.as_deref())
                                    .unwrap_or("null");
                                let selected_field = state.selected_cell == Some((row_index, col));
                                ui.horizontal_top(|ui| {
                                    ui.add_sized(
                                        [130.0, 16.0],
                                        egui::Label::new(
                                            RichText::new(name).monospace().size(10.0).color(
                                                if selected_field {
                                                    theme::blue()
                                                } else {
                                                    theme::muted()
                                                },
                                            ),
                                        ),
                                    );
                                    let response = ui.add(
                                        egui::Button::new(
                                            RichText::new(value)
                                                .monospace()
                                                .size(11.0)
                                                .color(theme::ink()),
                                        )
                                        .frame(false),
                                    );
                                    if response.clicked() {
                                        state.selected_cell = Some((row_index, col));
                                    }
                                });
                            }
                        });
                }
            });
        return action;
    }

    let widths = visible_widths(set, state);
    let row_gutter = if state.row_numbers {
        set.rows.len().to_string().len() as f32 * 7.4 + 18.0
    } else {
        0.0
    };
    let total_columns_width: f32 = widths.iter().map(|(_, width)| *width).sum();
    let total_width = row_gutter + total_columns_width;
    let total_rows = order.len() + 1;
    let frozen_count = state.frozen_cols.min(widths.len());
    let frozen_width: f32 = widths.iter().take(frozen_count).map(|(_, w)| *w).sum();
    let mut col_offsets = Vec::with_capacity(widths.len());
    let mut cursor = 0.0_f32;
    for (_, width) in &widths {
        col_offsets.push(cursor);
        cursor += *width;
    }
    let current_selection = state.selected_cell;
    let numeric: Vec<bool> = widths
        .iter()
        .map(|(col, _)| grid::numeric_column(&set.rows, *col))
        .collect();
    let query_needle = state.query.trim().to_ascii_lowercase();
    let mut clicked_cell = None;
    let mut double_clicked_cell = None;
    let mut inspect_cell: Option<(usize, usize)> = None;
    let mut context_select: Option<(usize, usize)> = None;
    let mut context_delete: Option<usize> = None;
    let mut context_edit: Option<(usize, usize)> = None;
    let mut context_copy_row: Option<usize> = None;
    let mut context_duplicate: Option<usize> = None;
    let mut context_insert = false;
    let mut context_copy_selection = false;
    let mut settings_changed = false;
    let shift = ui.input(|input| input.modifiers.shift);
    egui::ScrollArea::both()
        .id_salt("results_grid")
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            let view = ui.max_rect();
            let origin = view.min;
            let scroll = viewport.min.to_vec2();
            ui.set_min_size(egui::vec2(
                total_width.max(view.width()),
                total_rows as f32 * ROW_HEIGHT,
            ));
            let scroll_left = origin.x + row_gutter + frozen_width;
            let left_clip = scroll_left.max(view.left());
            let scroll_clip = egui::Rect::from_min_max(
                egui::pos2(left_clip, view.top()),
                egui::pos2(view.right(), view.bottom()),
            );
            let frozen_clip = egui::Rect::from_min_max(
                egui::pos2(origin.x + row_gutter, view.top()),
                egui::pos2(
                    (origin.x + row_gutter + frozen_width).min(view.right()),
                    view.bottom(),
                ),
            );
            let start_row = (scroll.y / ROW_HEIGHT).floor().max(0.0) as usize;
            let end_row =
                (((scroll.y + view.height()) / ROW_HEIGHT).ceil() as usize + 2).min(total_rows);
            for display_row in start_row..end_row {
                let row_y = origin.y + display_row as f32 * ROW_HEIGHT - scroll.y;
                if row_y + ROW_HEIGHT < view.top() || row_y > view.bottom() {
                    continue;
                }
                if display_row == 0 {
                    // Header row: click to sort, drag right edge to resize.
                    let header_clip = view;
                    for (pos, (col, width)) in widths.iter().enumerate() {
                        let frozen = pos < frozen_count;
                        let x = if frozen {
                            origin.x + row_gutter + col_offsets[pos]
                        } else {
                            origin.x + row_gutter + col_offsets[pos] - scroll.x
                        };
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(x, row_y),
                            egui::vec2(*width, ROW_HEIGHT),
                        );
                        let clip = if frozen { frozen_clip } else { scroll_clip };
                        if !rect.intersects(clip) {
                            continue;
                        }
                        let response = ui.interact(
                            rect,
                            ui.make_persistent_id(("hdr", *col)),
                            egui::Sense::click_and_drag(),
                        );
                        if response.dragged() {
                            let delta = response.drag_delta().x;
                            if delta.abs() > 0.0 {
                                if state.explicit_widths.len() <= *col {
                                    state.explicit_widths.resize(*col + 1, None);
                                }
                                let base = state
                                    .explicit_widths
                                    .get(*col)
                                    .and_then(|value| *value)
                                    .unwrap_or(*width);
                                state.explicit_widths[*col] =
                                    Some((base + delta).clamp(64.0, 420.0));
                                state.widths_cache = None;
                                settings_changed = true;
                            }
                        }
                        let hovered = response.hovered();
                        let painter = ui.painter().with_clip_rect(rect.intersect(clip));
                        painter.rect_filled(
                            rect,
                            CornerRadius::ZERO,
                            if hovered {
                                theme::blue_soft()
                            } else {
                                theme::panel_hi()
                            },
                        );
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), rect.bottom() - 0.5),
                                egui::pos2(rect.right(), rect.bottom() - 0.5),
                            ],
                            Stroke::new(1.0, theme::line_strong()),
                        );
                        let color = if state.sort.is_some_and(|(c, _)| c == *col) {
                            theme::blue()
                        } else {
                            theme::muted()
                        };
                        let name = set.columns.get(*col).map(String::as_str).unwrap_or("");
                        let arrow = match state.sort {
                            Some((sorted, desc)) if sorted == *col => {
                                if desc {
                                    " ▼"
                                } else {
                                    " ▲"
                                }
                            }
                            _ => "",
                        };
                        painter.text(
                            egui::pos2(rect.left() + 10.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            format!("{name}{arrow}"),
                            FontId::new(11.5, egui::FontFamily::Monospace),
                            color,
                        );
                        if hovered || response.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                        }
                        if response.clicked() && !response.dragged() {
                            let descending = state.sort.is_some_and(|(c, desc)| c == *col && desc);
                            state.sort = Some((*col, !descending));
                        }
                    }
                    let _ = header_clip;
                    continue;
                }
                let Some(&row_index) = order.get(display_row - 1) else {
                    continue;
                };
                let row = &set.rows[row_index];
                let row_fill = if state.zebra && display_row % 2 == 1 {
                    theme::row_alt()
                } else {
                    theme::surface()
                };
                if state.row_numbers && row_gutter > 0.0 {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(origin.x, row_y),
                        egui::vec2(row_gutter, ROW_HEIGHT),
                    );
                    if rect.intersects(view) {
                        let painter = ui.painter().with_clip_rect(rect.intersect(view));
                        painter.rect_filled(rect, CornerRadius::ZERO, row_fill);
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), rect.bottom() - 0.5),
                                egui::pos2(rect.right(), rect.bottom() - 0.5),
                            ],
                            Stroke::new(0.5, theme::line_soft()),
                        );
                        painter.text(
                            egui::pos2(rect.right() - 9.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            format!("{}", row_index + 1),
                            FontId::new(11.0, egui::FontFamily::Monospace),
                            theme::faint(),
                        );
                    }
                }
                // Non-frozen columns first, then frozen columns so they sit on top.
                for pass in 0..2 {
                    for (pos, (col, width)) in widths.iter().enumerate() {
                        let frozen = pos < frozen_count;
                        if (pass == 0) == frozen {
                            continue;
                        }
                        let x = if frozen {
                            origin.x + row_gutter + col_offsets[pos]
                        } else {
                            origin.x + row_gutter + col_offsets[pos] - scroll.x
                        };
                        let rect = egui::Rect::from_min_size(
                            egui::pos2(x, row_y),
                            egui::vec2(*width, ROW_HEIGHT),
                        );
                        let clip = if frozen { frozen_clip } else { scroll_clip };
                        if !rect.intersects(clip) {
                            continue;
                        }
                        let cell_clip = rect.intersect(clip);
                        let value = row.get(*col).and_then(|cell| cell.as_deref());
                        let is_selected = current_selection == Some((row_index, *col));
                        let in_range = state.selection_contains(row_index, *col);
                        let is_match = !query_needle.is_empty()
                            && value
                                .is_some_and(|v| v.to_ascii_lowercase().contains(&query_needle));
                        let response = ui.interact(
                            rect,
                            ui.make_persistent_id(("cell", row_index, *col)),
                            egui::Sense::click_and_drag(),
                        );
                        let hovered = response.hovered();
                        let fill = if is_selected {
                            theme::blue_cell()
                        } else if in_range {
                            theme::blue_soft()
                        } else if hovered {
                            theme::panel_hi()
                        } else {
                            row_fill
                        };
                        if hovered {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let painter = ui.painter().with_clip_rect(cell_clip);
                        painter.rect_filled(rect, CornerRadius::ZERO, fill);
                        painter.line_segment(
                            [
                                egui::pos2(rect.left(), rect.bottom() - 0.5),
                                egui::pos2(rect.right(), rect.bottom() - 0.5),
                            ],
                            Stroke::new(0.5, theme::line_soft()),
                        );
                        if frozen && pos + 1 == frozen_count {
                            painter.line_segment(
                                [
                                    egui::pos2(rect.right() - 0.5, rect.top()),
                                    egui::pos2(rect.right() - 0.5, rect.bottom()),
                                ],
                                Stroke::new(1.2, theme::blue()),
                            );
                        }
                        let (text, color) = match value {
                            Some(value) if is_match => (value.to_owned(), theme::blue()),
                            Some(value) => (value.to_owned(), theme::ink()),
                            None => ("null".to_owned(), theme::faint()),
                        };
                        let is_numeric =
                            value.is_some() && numeric.get(pos).copied().unwrap_or(false);
                        let (align, text_pos) = if is_numeric {
                            (
                                Align2::RIGHT_CENTER,
                                egui::pos2(rect.right() - 10.0, rect.center().y),
                            )
                        } else {
                            (
                                Align2::LEFT_CENTER,
                                egui::pos2(rect.left() + 10.0, rect.center().y),
                            )
                        };
                        painter.text(
                            text_pos,
                            align,
                            text,
                            FontId::new(12.0, egui::FontFamily::Monospace),
                            color,
                        );
                        if is_selected {
                            painter.rect_stroke(
                                rect,
                                CornerRadius::ZERO,
                                Stroke::new(1.5, theme::blue()),
                                egui::StrokeKind::Inside,
                            );
                        }
                        if response.clicked() || response.dragged() {
                            clicked_cell = Some((row_index, *col));
                        }
                        if response.double_clicked() {
                            double_clicked_cell = Some((row_index, *col));
                        }
                        if response.secondary_clicked() {
                            context_select = Some((row_index, *col));
                        }
                        response.context_menu(|ui| {
                            if ui.button("Inspect cell").clicked() {
                                inspect_cell = Some((row_index, *col));
                                ui.close();
                            }
                            if ui.button("Copy cell").clicked() {
                                if let Some(value) = row.get(*col).and_then(|cell| cell.clone()) {
                                    ctx.copy_text(value);
                                }
                                ui.close();
                            }
                            if ui.button("Copy row").clicked() {
                                context_copy_row = Some(row_index);
                                ui.close();
                            }
                            if ui.button("Copy selection (TSV)").clicked() {
                                context_copy_selection = true;
                                ui.close();
                            }
                            if ui.button("Duplicate row...").clicked() {
                                context_duplicate = Some(row_index);
                                ui.close();
                            }
                            if ui.button("Insert row...").clicked() {
                                context_insert = true;
                                ui.close();
                            }
                            if ui.button("Edit cell...").clicked() {
                                context_edit = Some((row_index, *col));
                                ui.close();
                            }
                            if ui.button("Delete row...").clicked() {
                                context_delete = Some(row_index);
                                ui.close();
                            }
                        });
                    }
                }
            }
        });
    if let Some(cell) = clicked_cell {
        if shift {
            if state.selection_anchor.is_none() {
                state.selection_anchor = state.selected_cell.or(Some(cell));
            }
        } else {
            state.selection_anchor = None;
        }
        state.selected_cell = Some(cell);
    }
    if settings_changed {
        action = Some(GridAction::SettingsChanged);
    }
    if context_copy_selection && let Some(set) = results.get(*active_result) {
        let range = state
            .selection_range()
            .or_else(|| state.selected_cell.map(|(r, c)| (r, r, c, c)));
        if let Some((r0, r1, c0, c1)) = range {
            let mut lines = Vec::new();
            for row in r0..=r1.min(set.rows.len().saturating_sub(1)) {
                let Some(row_data) = set.rows.get(row) else {
                    continue;
                };
                let cells: Vec<String> = (c0..=c1.min(set.columns.len().saturating_sub(1)))
                    .map(|col| {
                        row_data
                            .get(col)
                            .cloned()
                            .flatten()
                            .unwrap_or_else(|| "null".into())
                    })
                    .collect();
                lines.push(cells.join("\t"));
            }
            ctx.copy_text(lines.join("\n"));
            action = Some(GridAction::Copied {
                message: "selection copied".into(),
            });
        }
    }
    if let Some(row) = context_duplicate {
        action = Some(GridAction::DuplicateRow { row });
    }
    if context_insert {
        action = Some(GridAction::InsertRow);
    }
    if let Some((row, col)) = context_edit {
        state.selected_cell = Some((row, col));
        action = Some(GridAction::Edit { row, col });
    }
    if let Some(row) = context_delete {
        action = Some(GridAction::DeleteRow { row });
    }
    if let Some(row) = context_copy_row {
        action = Some(GridAction::CopyRow { row });
    }
    if let Some((row, col)) = context_select {
        state.selected_cell = Some((row, col));
    }
    if let Some((row, col)) = inspect_cell {
        state.selected_cell = Some((row, col));
        if let Some(value) = set
            .rows
            .get(row)
            .and_then(|row| row.get(col))
            .and_then(|cell| cell.clone())
        {
            action = Some(GridAction::Inspect {
                row,
                col,
                value: grid::pretty_cell(&value),
            });
        }
    } else if let Some((row, col)) = double_clicked_cell {
        state.selected_cell = Some((row, col));
        if let Some(value) = set
            .rows
            .get(row)
            .and_then(|row| row.get(col))
            .and_then(|cell| cell.clone())
        {
            action = Some(GridAction::Inspect {
                row,
                col,
                value: grid::pretty_cell(&value),
            });
        }
    }
    action
}

fn result_tab(
    ui: &mut egui::Ui,
    label: &str,
    count: Option<usize>,
    selected: bool,
) -> egui::Response {
    let label_font = FontId::new(12.5, egui::FontFamily::Proportional);
    let count_font = FontId::new(11.0, egui::FontFamily::Monospace);
    let label_width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), label_font.clone(), theme::ink())
        .size()
        .x;
    let count_text = count.map(|count| count.to_string());
    let count_width = count_text
        .as_ref()
        .map(|text| {
            ui.painter()
                .layout_no_wrap(text.clone(), count_font.clone(), theme::blue())
                .size()
                .x
        })
        .unwrap_or(0.0);
    let width = label_width
        + 20.0
        + if count_text.is_some() {
            count_width + 10.0
        } else {
            0.0
        };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::click());
    let hovered = response.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    if selected {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.left() + 2.0, rect.bottom() - 2.0),
                egui::pos2(rect.right() - 2.0, rect.bottom()),
            ),
            CornerRadius::same(1),
            theme::blue(),
        );
    }
    painter.text(
        egui::pos2(rect.left() + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        label_font,
        if selected || hovered {
            theme::ink()
        } else {
            theme::muted()
        },
    );
    if let Some(text) = count_text {
        painter.text(
            egui::pos2(rect.left() + 10.0 + label_width + 4.0, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            count_font,
            if selected {
                theme::blue()
            } else {
                theme::faint()
            },
        );
    }
    response
}

fn grid_button(ui: &mut egui::Ui, label: &str, accent: bool) -> egui::Response {
    let (fg, fill, stroke) = if accent {
        (theme::blue(), theme::blue_soft(), theme::blue())
    } else {
        (theme::ink(), theme::panel_hi(), theme::line())
    };
    ui.add(
        egui::Button::new(RichText::new(label).size(11.5).color(fg))
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(CornerRadius::same(5)),
    )
}

fn footer_button(ui: &mut egui::Ui, label: &str, color: eframe::egui::Color32) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.0).color(color))
            .fill(theme::surface())
            .stroke(Stroke::new(1.0, theme::line()))
            .corner_radius(CornerRadius::same(4)),
    )
}

fn row_order(set: &ResultSet, state: &GridUiState) -> Vec<usize> {
    let needle = state.query.trim().to_ascii_lowercase();
    let mut indices: Vec<usize> = (0..set.rows.len())
        .filter(|&index| {
            if needle.is_empty() || !state.filter_only {
                return true;
            }
            set.rows[index]
                .iter()
                .flatten()
                .any(|cell| cell.to_ascii_lowercase().contains(&needle))
        })
        .collect();
    if let Some((col, desc)) = state.sort
        && col < set.columns.len()
    {
        let numeric = grid::numeric_column(&set.rows, col);
        indices.sort_by(|&left, &right| {
            let a = set.rows[left].get(col).and_then(|cell| cell.as_deref());
            let b = set.rows[right].get(col).and_then(|cell| cell.as_deref());
            let ordering = if numeric {
                let parse = |value: Option<&str>| {
                    value
                        .and_then(|v| v.parse::<f64>().ok())
                        .unwrap_or(f64::NAN)
                };
                parse(a)
                    .partial_cmp(&parse(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            } else {
                a.unwrap_or("").cmp(b.unwrap_or(""))
            };
            if desc { ordering.reverse() } else { ordering }
        });
    }
    indices
}

fn visible_widths(set: &ResultSet, state: &mut GridUiState) -> Vec<(usize, f32)> {
    let key = (
        set as *const ResultSet as usize,
        set.rows.len(),
        set.columns.len(),
    );
    let widths = match &state.widths_cache {
        Some((ptr, rows, cols, widths)) if (*ptr, *rows, *cols) == key => widths.clone(),
        _ => {
            let widths = column_widths(set);
            state.widths_cache = Some((key.0, key.1, key.2, widths.clone()));
            widths
        }
    };
    widths
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !state.hidden_columns.contains(index))
        .map(|(index, width)| {
            let width = state
                .explicit_widths
                .get(index)
                .and_then(|value| *value)
                .unwrap_or(width);
            (index, width.clamp(64.0, 420.0))
        })
        .collect()
}

fn copy_selected(ctx: &egui::Context, set: &ResultSet, selected: Option<(usize, usize)>) {
    let Some((row, col)) = selected else {
        return;
    };
    if let Some(value) = set
        .rows
        .get(row)
        .and_then(|row| row.get(col))
        .and_then(|cell| cell.clone())
    {
        ctx.copy_text(value);
    }
}

pub fn format_row(set: &ResultSet, row: usize) -> String {
    set.rows
        .get(row)
        .map(|cells| {
            cells
                .iter()
                .map(|cell| cell.clone().unwrap_or_else(|| "null".into()))
                .collect::<Vec<_>>()
                .join("\t")
        })
        .unwrap_or_default()
}

fn column_widths(set: &ResultSet) -> Vec<f32> {
    let mut widths = vec![0usize; set.columns.len()];
    for (col, width) in widths.iter_mut().enumerate() {
        let header = set.columns.get(col).map_or(0, |name| name.chars().count());
        *width = header;
    }
    for row in set.rows.iter().take(MAX_SAMPLE_ROWS) {
        for (col, width) in widths.iter_mut().enumerate() {
            let chars = row
                .get(col)
                .and_then(|cell| cell.as_deref())
                .map_or(4, |text| text.chars().count());
            *width = (*width).max(chars);
        }
    }
    widths
        .into_iter()
        .map(|chars| (chars.clamp(5, 42) as f32) * 7.4 + 28.0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::column_widths;
    use pgx_db::result::ResultSet;
    use std::time::Duration;

    #[test]
    fn range_and_hidden_column_helpers_work() {
        let mut state = super::GridUiState {
            selected_cell: Some((1, 2)),
            selection_anchor: Some((0, 1)),
            ..Default::default()
        };
        assert_eq!(state.selection_range(), Some((0, 1, 1, 2)));
        assert!(state.selection_contains(1, 2));
        assert!(!state.selection_contains(2, 2));
        state.hidden_columns.insert(1);
        state.explicit_widths = vec![Some(120.0), None, Some(90.0)];
        assert_eq!(state.explicit_width_values(), vec![120.0, 0.0, 90.0]);
    }

    #[test]
    fn widths_are_clamped_and_nonzero() {
        let mut set = ResultSet::new("SELECT 1".into(), Duration::ZERO);
        set.columns = vec![
            "id".into(),
            "very_long_column_name_that_gets_clamped".into(),
        ];
        set.rows = vec![vec![Some("1".into()), Some("x".repeat(120))]];
        let widths = column_widths(&set);
        assert_eq!(widths.len(), 2);
        assert!(widths[0] >= 50.0);
        assert!(widths[1] <= 42.0 * 7.4 + 28.0);
    }
}
