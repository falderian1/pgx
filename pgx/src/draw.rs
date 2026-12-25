use super::*;

pub(crate) fn draw(frame: &mut Frame<'_>, state: &AppState) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    if area.width < 20 || area.height < 7 {
        frame.render_widget(
            ratatui::widgets::Paragraph::new("pgx: terminal too small"),
            area,
        );
        return;
    }
    let theme = &state.theme;
    let rects = compute(area, &state.layout);
    let tab_hint = if state.connected {
        let handle = pgx_ui::pages::handle_from_label(&state.connection_label);
        let short: String = handle.chars().take(22).collect();
        format!("{short} · Space w closes tab")
    } else {
        "Space w closes tab".to_owned()
    };

    if state.help_open {
        let all_rows = pgx_ui::help::rows_for_tab_with_global(
            &state.keymap,
            &state.global_keymap,
            state.help_tab,
        );
        let rows = pgx_ui::help::filter_rows(&all_rows, &state.help_filter);
        let visible = area.height.saturating_sub(2) as usize;
        let max_scroll = rows.len().saturating_sub(visible);
        let scroll = state.help_scroll.min(max_scroll);
        pgx_ui::help::render_tab_scrolled(
            frame,
            frame.area(),
            rows.as_slice(),
            state.help_tab,
            &state.help_filter,
            state.help_searching,
            scroll,
            theme,
        );
        return;
    }

    if state.pager.open {
        pgx_ui::pager::render(frame, frame.area(), &state.pager, theme);
        return;
    }

    pgx_ui::pages::render_tabs(frame, rects.tabs, state.page, theme);

    match state.page {
        pgx_ui::pages::Page::Sql => {
            pgx_ui::tabs::render_bar(frame, rects.editor_tabs, &state.tabs, &tab_hint, theme);
            editor::render(
                frame,
                rects.editor,
                &state.editor,
                theme,
                state.error_caret,
                state.focus == Pane::Editor,
            );
            let meta = match state
                .results
                .get(state.result_index)
                .or_else(|| state.results.first())
                .or(state.results.last())
            {
                Some(set) => {
                    format!("{} rows · {} ms", set.rows.len(), set.elapsed.as_millis())
                }
                None => String::new(),
            };
            pgx_ui::pages::render_panel_tabs(
                frame,
                rects.panel_tabs,
                state.panel_tab,
                &meta,
                theme,
            );
            if state.panel_tab == pgx_ui::pages::PanelTab::Results {
                results::render(
                    frame,
                    rects.results,
                    &state.results,
                    state.result_index,
                    &state.grid,
                    theme,
                    state.focus == Pane::Results,
                );
                if state.grid.inspecting
                    && let Some(set) = state.active_set()
                    && let Some(popup) = clamp_popup(
                        rects.results,
                        rects.results.x.saturating_add(2),
                        rects.results.y.saturating_add(2),
                        rects.results.width.saturating_sub(4).min(70),
                        rects.results.height.saturating_sub(4),
                    )
                {
                    let plan_text = if set.columns.len() == 1
                        && state
                            .result_sql
                            .as_deref()
                            .is_some_and(crate::guard::is_explain)
                    {
                        let text: String = set
                            .rows
                            .iter()
                            .filter_map(|row| row.first().and_then(|cell| cell.clone()))
                            .collect::<Vec<_>>()
                            .join("\n");
                        text.contains("cost=").then_some(text)
                    } else {
                        None
                    };
                    if let Some(text) = plan_text {
                        let lines = pgx_ui::explain::build(&text);
                        let slow = pgx_ui::explain::slowest(&lines);
                        pgx_ui::explain::render_scrolled(
                            frame,
                            popup,
                            &lines,
                            slow,
                            theme,
                            state.grid.detail_scroll,
                        );
                    } else {
                        results::render_inspector(frame, popup, set, &state.grid, theme);
                    }
                }
            } else {
                use ratatui::{
                    style::{Modifier, Style},
                    text::{Line, Span},
                    widgets::{Block, Borders, Paragraph},
                };
                let focused = state.focus == Pane::Results;
                let border = if focused {
                    theme.accent()
                } else {
                    theme.border()
                };
                let block = Block::default()
                    .borders(Borders::ALL)
                    .border_type(theme.border_type())
                    .title(format!(
                        "messages · {} notifications · {} toasts",
                        state.notifications.len(),
                        state.toasts.history().len()
                    ))
                    .border_style(Style::new().fg(border))
                    .style(Style::new().fg(theme.foreground()).bg(theme.background()));
                let inner = block.inner(rects.results);
                frame.render_widget(block, rects.results);
                let mut lines: Vec<Line<'static>> = Vec::new();
                let prompt = if state.notifications_filtering {
                    format!(" /{}▌  Enter apply · Esc cancel", state.notify_filter)
                } else if !state.notify_filter.is_empty() {
                    format!(
                        " /{}  ({} matches)  c clear · Esc back",
                        state.notify_filter,
                        state.notifications_filtered().len()
                    )
                } else {
                    " / filter · c clear · Esc back".to_owned()
                };
                lines.push(Line::from(Span::styled(
                    prompt,
                    Style::new().fg(if state.notifications_filtering {
                        theme.accent()
                    } else {
                        theme.muted()
                    }),
                )));
                let messages = state.notifications_filtered();
                if messages.is_empty() {
                    lines.push(Line::from(Span::styled(
                        if state.notifications.is_empty() {
                            " no notifications yet — :listen channel"
                        } else {
                            " no matching notifications"
                        },
                        Style::new().fg(theme.muted()),
                    )));
                } else {
                    let reserve_for_toasts = inner.height as usize > 8;
                    let limit = if reserve_for_toasts {
                        (inner.height as usize).saturating_sub(5)
                    } else {
                        inner.height as usize
                    };
                    let total_messages = messages.len();
                    let visible_messages = limit.saturating_sub(1).max(1);
                    let max_scroll = total_messages.saturating_sub(visible_messages);
                    let scroll = state.notifications_scroll.min(max_scroll);
                    for message in messages.into_iter().skip(scroll).take(visible_messages) {
                        lines.push(Line::from(vec![
                            Span::styled(
                                format!(" {} ", message.channel),
                                Style::new()
                                    .fg(theme.accent_text())
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                message.payload.clone(),
                                Style::new().fg(theme.foreground()),
                            ),
                        ]));
                    }
                    if inner.height > 0 {
                        pgx_ui::scroll::render_vertical(
                            frame,
                            rects.results,
                            scroll,
                            visible_messages,
                            total_messages,
                            theme,
                        );
                    }
                }
                if !state.toasts.history().is_empty() && inner.height as usize > 5 {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        " recent toasts",
                        Style::new()
                            .fg(theme.foreground())
                            .add_modifier(Modifier::BOLD),
                    )));
                    for toast in state.toasts.history().iter().take(4) {
                        lines.push(Line::from(Span::styled(
                            format!("  {toast}"),
                            Style::new().fg(theme.muted()),
                        )));
                    }
                }
                lines.truncate(inner.height as usize);
                frame.render_widget(Paragraph::new(lines), inner);
            }

            tree::render(
                frame,
                rects.tree,
                &state.tree,
                theme,
                state.focus == Pane::Tree,
            );
        }
        pgx_ui::pages::Page::History => {
            let entries = state.history_filtered();
            let scope = if state.connected && !state.history_scope_all {
                "current"
            } else {
                "all"
            };
            let scope_tag = if scope == "current" { "cur" } else { "all" };
            let title = if state.history_query.is_empty() {
                if rects.tree.width >= 20 {
                    format!("history · {scope}")
                } else {
                    format!("history [{scope_tag}]")
                }
            } else if rects.tree.width >= 26 {
                format!("history · {scope} /{}", state.history_query)
            } else {
                format!("history /{}", state.history_query)
            };
            pgx_ui::pages::render_history_sidebar(
                frame,
                rects.tree,
                &entries,
                state.history_selected,
                &title,
                state.focus == Pane::Tree,
                theme,
            );
            pgx_ui::pages::render_history_page(
                frame,
                rects.main,
                &entries,
                state.history_selected,
                state.history_top,
                theme,
            );
        }
        pgx_ui::pages::Page::Connections => {
            let handle = pgx_ui::pages::handle_from_label(&state.connection_label);
            pgx_ui::pages::render_connections_sidebar(
                frame,
                rects.tree,
                pgx_ui::pages::ConnectionsSidebarView {
                    entries: state.connections.entries(),
                    selected: state.conn_selected,
                    current_handle: &handle,
                    connected: state.connected,
                    focused: state.focus == Pane::Tree && state.conn_form.is_none(),
                    editing: state.conn_form.is_some(),
                },
                theme,
            );
            if let Some(form) = &state.conn_form {
                pgx_ui::pages::render_connection_form(frame, rects.main, form, theme);
            } else {
                pgx_ui::pages::render_connections(
                    frame,
                    rects.main,
                    pgx_ui::pages::ConnectionsView {
                        entries: state.connections.entries(),
                        selected: state.conn_selected,
                        current_label: &state.connection_label,
                        txn: &state.txn,
                        read_only: state.read_only,
                        connected: state.connected,
                    },
                    theme,
                );
            }
        }
        pgx_ui::pages::Page::Settings => {
            let content = pgx_ui::layout::content_area(&rects);
            let design = pgx_ui::design::active(
                &state.theme_name,
                &state.layout,
                state.grid.zebra,
                state.grid.show_rownums,
                state.casual_editing,
            )
            .map(|design| design.name)
            .unwrap_or("custom");
            pgx_ui::pages::render_settings(
                frame,
                content,
                pgx_ui::pages::SettingsView {
                    theme_name: &state.theme_name,
                    tree_width: state.layout.tree_width,
                    editor_height: state.layout.editor_height,
                    read_only: state.read_only,
                    confirm_dangerous: state.confirm_dangerous,
                    zebra: state.grid.zebra,
                    row_numbers: state.grid.show_rownums,
                    casual: state.casual_editing,
                    design,
                    compact: state.layout.compact,
                    selected: state.settings_selected,
                },
                true,
                theme,
            );
        }
        pgx_ui::pages::Page::Schema => {
            let content = pgx_ui::layout::content_area(&rects);
            pgx_ui::schema_map::render(
                frame,
                content,
                &state.schema_map,
                &state.schema_graph,
                theme,
            );
        }
    }

    let mode = if state.data_edit_prompt.is_some() {
        "edit cell"
    } else if state.snippet_prompt.is_some() {
        "snippet"
    } else if state.mode == action::Mode::Command {
        state.mode.label()
    } else if state.casual_editing && state.editor.mode == pgx_edit::mode::Mode::Insert {
        "edit"
    } else if state.casual_editing {
        "casual"
    } else {
        state.editor.mode.label()
    };
    let focus_label: String = match state.page {
        pgx_ui::pages::Page::Sql => state.focus.label().to_owned(),
        pgx_ui::pages::Page::History => {
            if state.focus == Pane::Tree {
                "sidebar".into()
            } else {
                "history".into()
            }
        }
        pgx_ui::pages::Page::Connections => {
            if state.focus == Pane::Tree {
                "sidebar".into()
            } else {
                "connections".into()
            }
        }
        pgx_ui::pages::Page::Settings => "settings".into(),
        pgx_ui::pages::Page::Schema => "schema".into(),
    };
    let handle = pgx_ui::pages::handle_from_label(&state.connection_label);
    let conn_short: String = handle.chars().take(36).collect();
    let mut details: Vec<&str> = vec![state.txn.as_str()];
    if state.read_only {
        details.push("read-only");
    }
    details.push(conn_short.as_str());
    details.push(state.status_message.as_str());
    let macro_badge = state
        .macro_recording
        .as_ref()
        .map(|recording| format!("REC {}", recording.name));
    if let Some(badge) = macro_badge.as_deref() {
        details.push(badge);
    }
    let notify_badge =
        (state.notifications_unseen > 0).then(|| format!("notify {}", state.notifications_unseen));
    if let Some(badge) = notify_badge.as_deref() {
        details.push(badge);
    }
    if state.copy_running {
        details.push("copy running");
    }
    let right: String = match state.page {
        pgx_ui::pages::Page::Sql => {
            if state.focus == Pane::Results {
                let (row, rows, cols) = if let Some(set) = state.active_set() {
                    let indices = pgx_ui::results::visible_row_indices(set, &state.grid);
                    let position = indices
                        .iter()
                        .position(|row| *row == state.grid.row)
                        .map_or(0, |index| index + 1);
                    let cols =
                        set.columns.len() - state.grid.hidden_columns.len().min(set.columns.len());
                    (
                        if indices.is_empty() { 0 } else { position },
                        indices.len(),
                        cols,
                    )
                } else {
                    (0, 0, 0)
                };
                format!(
                    "row {}/{} · col {}/{}",
                    row,
                    rows,
                    if cols == 0 { 0 } else { state.grid.col + 1 },
                    cols
                )
            } else {
                let head = state.editor.selection.head();
                format!(
                    "Ln {}, Col {} · SQL",
                    state.editor.buffer.line_of(head) + 1,
                    state.editor.buffer.column(head) + 1
                )
            }
        }
        _ => String::new(),
    };
    status::render(
        frame,
        rects.status,
        &focus_label,
        mode,
        theme,
        &details,
        &right,
    );
    let hint_line: String;
    let hint_text = if state.syntax_hints
        && state.page == pgx_ui::pages::Page::Sql
        && state.focus == Pane::Editor
        && state.mode != action::Mode::Command
        && state.export_dialog.is_none()
        && state.copy_wizard.is_none()
        && state.snippet_manager.is_none()
        && state.keymap_editor.is_none()
        && state.macro_manager.is_none()
        && state.pending_confirm.is_none()
    {
        let head = state.editor.selection.head();
        let before = state.editor.buffer.slice(0, head);
        let base = state.context_hints().to_owned();
        match pgx_edit::syntax::hint(&before) {
            Some(suggestion) => {
                hint_line = format!("{base} · hint: {suggestion}");
                hint_line.as_str()
            }
            None => {
                hint_line = base;
                hint_line.as_str()
            }
        }
    } else {
        state.context_hints()
    };
    pgx_ui::hints::render(frame, rects.hint, hint_text, theme);
    let (command_active, command_prompt, command_buffer) =
        if let Some(prompt) = &state.data_edit_prompt {
            (true, format!("{}: ", prompt.column), state.command.as_str())
        } else if let Some(prompt) = &state.snippet_prompt {
            (
                true,
                format!("{}: ", prompt.current_name()),
                state.command.as_str(),
            )
        } else {
            (
                state.mode == action::Mode::Command,
                ":".to_owned(),
                state.command.as_str(),
            )
        };
    command::render_with_prompt(
        frame,
        rects.command,
        command_active,
        &command_prompt,
        command_buffer,
        theme,
    );

    if state.page == pgx_ui::pages::Page::Sql
        && state.completion.open
        && !state.completion.candidates.is_empty()
    {
        let desired = state.completion.candidates.len().min(12).saturating_add(2) as u16;
        let height = desired.min(rects.editor.height);
        let width = 40.min(rects.editor.width.saturating_sub(2));
        let x = rects
            .editor
            .x
            .saturating_add(rects.editor.width.saturating_sub(width));
        let y = rects
            .editor
            .y
            .saturating_add(rects.editor.height.saturating_sub(height.saturating_add(1)));
        if let Some(popup) = clamp_popup(area, x, y, width, height) {
            pgx_ui::completion::render(frame, popup, &state.completion, theme);
        }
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
        if let Some(popup) = clamp_popup(area, x, y, width, height) {
            pgx_ui::picker::render(frame, popup, &state.picker, theme);
        }
    }

    if state.page == pgx_ui::pages::Page::Sql && state.editor_searching {
        let width = 60.min(area.width.saturating_sub(2));
        let height = 3.min(area.height);
        let x = area
            .x
            .saturating_add(area.width.saturating_sub(width.saturating_add(1)));
        let y = area.y.saturating_add(1);
        if let Some(popup) = clamp_popup(area, x, y, width, height) {
            pgx_ui::editor::render_search_prompt_state(
                frame,
                popup,
                &state.editor_search,
                &state.editor_search_replacement,
                state.editor_search_replacing,
                state.editor_search_regex,
                theme,
            );
        }
    }

    if state.connecting && area.width >= 20 && area.height >= 6 {
        let width = 72.min(area.width.saturating_sub(4));
        let height = 3.min(area.height.saturating_sub(2));
        let x = area.x + (area.width.saturating_sub(width)) / 2;
        let y = rects.tabs.y + rects.tabs.height;
        let banner = Rect {
            x,
            y,
            width,
            height,
        };
        frame.render_widget(ratatui::widgets::Clear, banner);
        let spinner = ["◐", "◓", "◑", "◒"][(state
            .connect_started
            .map(|started| started.elapsed().as_millis() / 120)
            .unwrap_or(0)
            % 4) as usize];
        let elapsed = state
            .connect_started
            .map(|started| started.elapsed().as_secs())
            .unwrap_or(0);
        let label = if state.connect_label.is_empty() {
            "server"
        } else {
            state.connect_label.as_str()
        };
        let message = format!("connecting to {label} {elapsed}s · Esc cancel");
        let widget = ratatui::widgets::Paragraph::new(Line::from(vec![
            Span::styled(format!(" {spinner} "), Style::new().fg(theme.accent())),
            Span::styled(message, Style::new().fg(theme.foreground())),
        ]))
        .block(
            ratatui::widgets::Block::default()
                .borders(ratatui::widgets::Borders::ALL)
                .border_type(theme.border_type())
                .border_style(Style::new().fg(theme.accent()))
                .style(Style::new().bg(theme.background())),
        );
        frame.render_widget(widget, banner);
    }

    if state.connection_lost && area.width >= 20 && area.height >= 6 {
        let width = 72.min(area.width.saturating_sub(4));
        let height = 3.min(area.height.saturating_sub(2));
        let x = area.x + (area.width.saturating_sub(width)) / 2;
        let y = rects.tabs.y + rects.tabs.height;
        let banner = Rect {
            x,
            y,
            width,
            height,
        };
        frame.render_widget(ratatui::widgets::Clear, banner);
        let last = state
            .last_connected_at
            .map(format_clock)
            .map(|clock| format!(" · last connected {clock}"))
            .unwrap_or_default();
        let message = format!(
            "— retry in {}s{} · Enter now",
            state.reconnect_remaining, last
        );
        let widget = ratatui::widgets::Paragraph::new(ratatui::text::Line::from(vec![
            ratatui::text::Span::styled(
                " ⚠ connection lost ",
                ratatui::style::Style::new()
                    .fg(theme.error())
                    .add_modifier(ratatui::style::Modifier::BOLD),
            ),
            ratatui::text::Span::styled(
                message,
                ratatui::style::Style::new().fg(theme.foreground()),
            ),
        ]))
        .block(
            ratatui::widgets::Block::default()
                .borders(ratatui::widgets::Borders::ALL)
                .border_type(theme.border_type())
                .border_style(ratatui::style::Style::new().fg(theme.error()))
                .style(ratatui::style::Style::new().bg(theme.background())),
        );
        frame.render_widget(widget, banner);
    }

    if let Some(request) = &state.pending_confirm {
        let danger = crate::guard::classify(&request.sql)
            .map(|danger| format!("{danger:?}"))
            .unwrap_or_else(|| "flagged statement".into());
        let summary: String = request.sql.split_whitespace().collect::<Vec<_>>().join(" ");
        let clipped: String = summary.chars().take(180).collect();
        let lines = vec![
            Line::from(Span::styled(
                format!("⚠ {danger}"),
                Style::new()
                    .fg(theme.error())
                    .add_modifier(ratatui::style::Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(clipped),
            Line::from(""),
            Line::from(Span::styled(
                "This statement may affect many rows or remove schema objects.",
                Style::new().fg(theme.muted()),
            )),
        ];
        pgx_ui::modal::render(
            frame,
            frame.area(),
            "confirm dangerous statement",
            "y / Enter run · n / Esc cancel",
            lines,
            76,
            12,
            theme,
        );
    }

    if let Some(dialog) = &state.export_dialog {
        let width = 72.min(area.width.saturating_sub(8));
        let inner = usize::from(width.saturating_sub(4));
        let mut lines = vec![
            pgx_ui::modal::selectable_line(
                if dialog.field == 0 { ">" } else { " " },
                &format!("format: {}", dialog.format.label()),
                dialog.field == 0,
                inner,
                theme,
            ),
            pgx_ui::modal::selectable_line(
                if dialog.field == 1 { ">" } else { " " },
                &format!("path: {}▌", dialog.path),
                dialog.field == 1,
                inner,
                theme,
            ),
            Line::from(Span::styled(
                "recent directories:",
                Style::new().fg(theme.muted()),
            )),
        ];
        if state.recent_export_dirs.is_empty() {
            lines.push(Line::from(Span::styled(
                "  (none yet)",
                Style::new().fg(theme.muted()),
            )));
        } else {
            for (index, dir) in state.recent_export_dirs.iter().rev().take(5).enumerate() {
                let selected = dialog.field == 2
                    && state
                        .recent_export_dirs
                        .len()
                        .saturating_sub(1)
                        .saturating_sub(index)
                        == dialog.recent_selected;
                lines.push(pgx_ui::modal::selectable_line(
                    if selected { ">" } else { " " },
                    dir,
                    selected,
                    inner,
                    theme,
                ));
            }
        }
        pgx_ui::modal::render(
            frame,
            frame.area(),
            "export results",
            "Tab field · ←/→ value · Enter export · Esc cancel",
            lines,
            72,
            12,
            theme,
        );
    }

    if let Some(wizard) = &state.copy_wizard {
        let width = 78.min(area.width.saturating_sub(8));
        let inner = usize::from(width.saturating_sub(4));
        let direction = match wizard.direction {
            action::CopyDirection::Import => "import (file → table)",
            action::CopyDirection::Export => "export (table → file)",
        };
        let field_line = |index: usize, label: &str, value: &str| {
            pgx_ui::modal::selectable_line(
                if wizard.field == index { ">" } else { " " },
                &format!("{label}: {value}"),
                wizard.field == index,
                inner,
                theme,
            )
        };
        let mut lines = vec![
            field_line(0, "direction (i/e)", direction),
            field_line(1, "format (f)", wizard.format.label()),
            field_line(2, "table", &format!("{}▌", wizard.table)),
            field_line(3, "path", &format!("{}▌", wizard.path)),
            field_line(
                4,
                "columns (optional mapping)",
                &format!("{}▌", wizard.columns),
            ),
            Line::from(Span::styled("preview:", Style::new().fg(theme.muted()))),
        ];
        for preview in wizard.preview.iter().take(8) {
            let text: String = preview.chars().take(inner).collect();
            lines.push(Line::from(text));
        }
        pgx_ui::modal::render(
            frame,
            frame.area(),
            "copy wizard",
            "Tab field · i/e direction · f format · Enter run · Esc cancel",
            lines,
            78,
            16,
            theme,
        );
    }

    if let Some(manager) = &state.snippet_manager {
        let width = 74.min(area.width.saturating_sub(8));
        let inner = usize::from(width.saturating_sub(4));
        let (lines, title, hint) = if let Some(edit) = &manager.editing {
            let field = |index: usize, label: &str, value: &str| {
                pgx_ui::modal::selectable_line(
                    if edit.field == index { ">" } else { " " },
                    &format!("{label}: {value}▌"),
                    edit.field == index,
                    inner,
                    theme,
                )
            };
            (
                vec![
                    field(0, "name", &edit.name),
                    field(1, "body", &edit.body),
                    field(2, "description", &edit.description),
                ],
                if edit.original.is_some() {
                    "edit snippet"
                } else {
                    "new snippet"
                },
                "Tab field · Enter save · Esc cancel",
            )
        } else {
            let names = state.snippet_names();
            let mut lines = Vec::new();
            if names.is_empty() {
                lines.push(Line::from(Span::styled(
                    "  no snippets yet — press n to create",
                    Style::new().fg(theme.muted()),
                )));
            }
            for (index, name) in names.iter().enumerate() {
                let selected = index == manager.selected.min(names.len().saturating_sub(1));
                lines.push(pgx_ui::modal::selectable_line(
                    if selected { ">" } else { " " },
                    name,
                    selected,
                    inner,
                    theme,
                ));
            }
            (
                lines,
                "snippet manager",
                "j/k select · Enter/e edit · n new · d delete · Esc close",
            )
        };
        pgx_ui::modal::render(frame, frame.area(), title, hint, lines, 74, 14, theme);
    }

    if let Some(editor) = &state.keymap_editor {
        let entries = state.keymap_entries();
        let width = 78.min(area.width.saturating_sub(8));
        let inner = usize::from(width.saturating_sub(4));
        let status_style = Style::new().fg(if editor.conflict.is_some() {
            theme.error()
        } else {
            theme.accent()
        });
        let status_text = if editor.capturing {
            format!(
                "capturing: {}",
                if editor.captured.is_empty() {
                    "(press keys)".to_owned()
                } else {
                    editor
                        .captured
                        .iter()
                        .map(pgx_edit::keymap::key_label)
                        .collect::<Vec<_>>()
                        .join(" ")
                }
            )
        } else {
            editor.message.clone()
        };
        let mut lines = vec![Line::from(Span::styled(status_text, status_style))];
        if let Some(conflict) = &editor.conflict {
            lines.push(Line::from(Span::styled(
                format!(" ⚠ {conflict}"),
                Style::new().fg(theme.error()),
            )));
        }
        let start = editor.selected.saturating_sub(6);
        for (index, (id, keys, _)) in entries.iter().enumerate().skip(start).take(12) {
            let selected = index == editor.selected;
            let keys = keys
                .iter()
                .map(pgx_edit::keymap::key_label)
                .collect::<Vec<_>>()
                .join(" ");
            lines.push(pgx_ui::modal::selectable_line(
                if selected { ">" } else { " " },
                &format!("{id}  [{keys}]"),
                selected,
                inner,
                theme,
            ));
        }
        pgx_ui::modal::render(
            frame,
            frame.area(),
            "keymap editor",
            "j/k move · Enter rebind · x restore default · r reset all · Esc close",
            lines,
            78,
            18,
            theme,
        );
    }

    if let Some(manager) = &state.macro_manager {
        let width = 74.min(area.width.saturating_sub(8));
        let inner = usize::from(width.saturating_sub(4));
        let names = state.macro_names();
        let mut lines = vec![Line::from(Span::styled(
            if let Some(recording) = &state.macro_recording {
                format!(
                    "● recording {} ({} bytes) — r to stop",
                    recording.name,
                    recording.body.len()
                )
            } else {
                "not recording — r starts :macro record".into()
            },
            Style::new().fg(theme.accent()),
        ))];
        if names.is_empty() {
            lines.push(Line::from(Span::styled(
                "  no macros yet — record or :macro add",
                Style::new().fg(theme.muted()),
            )));
        }
        for (index, name) in names.iter().enumerate() {
            let selected = index == manager.selected.min(names.len().saturating_sub(1));
            let body_preview = state
                .macros
                .get(name)
                .map(|entry| entry.body.split_whitespace().collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            let clipped: String = body_preview.chars().take(40).collect();
            lines.push(pgx_ui::modal::selectable_line(
                if selected { ">" } else { " " },
                &format!("{name}  {clipped}"),
                selected,
                inner,
                theme,
            ));
        }
        pgx_ui::modal::render(
            frame,
            frame.area(),
            "macro manager",
            "j/k select · Enter play · r record/stop · d delete · Esc close",
            lines,
            74,
            16,
            theme,
        );
    }

    if let Some(prompt) = &state.snippet_prompt {
        let width = 64.min(area.width.saturating_sub(8));
        let inner = usize::from(width.saturating_sub(4));
        let mut lines = Vec::new();
        for (index, name) in prompt.names.iter().enumerate() {
            let active = index == prompt.index;
            let value = if active {
                state.command.as_str()
            } else {
                prompt.values.get(index).map(String::as_str).unwrap_or("")
            };
            lines.push(pgx_ui::modal::selectable_line(
                if active { ">" } else { " " },
                &format!("{{{name}}}: {value}▌"),
                active,
                inner,
                theme,
            ));
        }
        pgx_ui::modal::render(
            frame,
            frame.area(),
            "snippet placeholders",
            "type value · Tab/Shift-Tab field · Enter next · Esc cancel",
            lines,
            64,
            14,
            theme,
        );
    }

    pgx_ui::context_menu::render(frame, frame.area(), &state.context, theme);

    pgx_ui::toast::render(frame, frame.area(), &state.toasts, theme);

    // The Space which-key menu has the highest z-index: draw it last so no
    // completion, picker, context menu, toast or page widget covers it.
    if !state.key_prefix.is_empty() || state.space_prefix {
        let height = 20.min(area.height.saturating_sub(3));
        let width = 42.min(area.width.saturating_sub(2));
        let x = area.x + area.width.saturating_sub(width + 1);
        // Keep the hint, status and command lines visible below the menu.
        let y = area.y + area.height.saturating_sub(height + 3);
        if let Some(popup) = clamp_popup(area, x, y, width, height) {
            if state.space_prefix {
                which_key::render_space(frame, popup, &state.global_keymap, theme);
            } else {
                which_key::render(frame, popup, &state.key_prefix, &state.keymap, theme);
            }
        }
    }
}
