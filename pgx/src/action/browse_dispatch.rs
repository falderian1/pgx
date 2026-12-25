use super::*;

impl AppState {
    pub(super) fn reduce_browse_dispatch(&mut self, action: Action) -> Option<Action> {
        match action {
            Action::PagerOpen => {
                // Page the current results pane content.
                let text = self.results_text();
                if text.trim().is_empty() {
                    self.status_message = "nothing to page — run a query first".into();
                    self.dirty = true;
                    return None;
                }
                self.pager.open(&text);
                self.status_message = "pager open".into();
                self.dirty = true;
                None
            }
            Action::ConnInfo => {
                let text = format!(
                    "connection: {}\ntransaction: {}\nread-only: {}\nstatus: {}",
                    self.connection_label,
                    self.txn,
                    if self.read_only { "yes" } else { "no" },
                    self.status_message
                );
                self.pager.open(&text);
                self.status_message = "connection info".into();
                self.dirty = true;
                None
            }
            Action::PagerClose => {
                self.pager.close();
                self.status_message.clear();
                self.dirty = true;
                None
            }
            Action::PagerScroll(delta) => {
                if self.pager.open {
                    self.pager.scroll_visual(
                        delta,
                        self.pager_visible_rows(),
                        self.pager_visible_cols(),
                    );
                    self.dirty = true;
                }
                None
            }
            Action::PagerGoto(end) => {
                if self.pager.open {
                    self.pager.goto_visual(
                        end,
                        self.pager_visible_rows(),
                        self.pager_visible_cols(),
                    );
                    self.dirty = true;
                }
                None
            }
            Action::PagerWrap => {
                if self.pager.open {
                    self.pager.wrap = !self.pager.wrap;
                    self.dirty = true;
                }
                None
            }
            Action::PagerSearchStart => {
                if self.pager.open {
                    self.pager.searching = true;
                    self.pager.query.clear();
                    self.dirty = true;
                }
                None
            }
            Action::PagerSearchChar(ch) => {
                if self.pager.open && self.pager.searching {
                    self.pager.query.push(ch);
                    self.dirty = true;
                }
                None
            }
            Action::PagerSearchBackspace => {
                if self.pager.open && self.pager.searching {
                    self.pager.query.pop();
                    self.dirty = true;
                }
                None
            }
            Action::PagerSearchSubmit => {
                if self.pager.open && self.pager.searching {
                    let query = self.pager.query.clone();
                    let count = self.pager.search(&query);
                    self.pager.searching = false;
                    let flags = format!(
                        "{}{}",
                        if self.pager.search_regex { " re" } else { "" },
                        if self.pager.case_sensitive { " Aa" } else { "" }
                    );
                    self.pager.status = format!("{count} matches{flags}");
                    self.dirty = true;
                }
                None
            }
            Action::PagerSearchToggleRegex => {
                if self.pager.open {
                    self.pager.toggle_regex();
                    if !self.pager.query.is_empty() {
                        let query = self.pager.query.clone();
                        let count = self.pager.search(&query);
                        self.pager.status = format!(
                            "{count} matches · regex {}",
                            if self.pager.search_regex { "on" } else { "off" }
                        );
                    }
                    self.status_message = format!(
                        "pager search: regex {}",
                        if self.pager.search_regex { "on" } else { "off" }
                    );
                    self.dirty = true;
                }
                None
            }
            Action::PagerSearchToggleCase => {
                if self.pager.open {
                    self.pager.toggle_case();
                    if !self.pager.query.is_empty() {
                        let query = self.pager.query.clone();
                        let count = self.pager.search(&query);
                        self.pager.status = format!(
                            "{count} matches · case {}",
                            if self.pager.case_sensitive {
                                "on"
                            } else {
                                "off"
                            }
                        );
                    }
                    self.status_message = format!(
                        "pager search: case {}",
                        if self.pager.case_sensitive {
                            "on"
                        } else {
                            "off"
                        }
                    );
                    self.dirty = true;
                }
                None
            }
            Action::PagerSearchCancel => {
                if self.pager.open && self.pager.searching {
                    self.pager.searching = false;
                    self.pager.query.clear();
                    self.dirty = true;
                }
                None
            }
            Action::PagerNextMatch(forward) => {
                if self.pager.open {
                    self.pager.next_match(forward);
                    self.dirty = true;
                }
                None
            }
            Action::TreeMove { down } => {
                self.tree.manual_scroll = false;
                if down {
                    self.tree.move_down();
                } else {
                    self.tree.move_up();
                }
                self.clamp_tree();
                self.dirty = true;
                None
            }
            Action::TreeGoto { end } => {
                let rows = self.tree.visible();
                if let Some((id, _)) = if end { rows.last() } else { rows.first() } {
                    self.tree.manual_scroll = false;
                    self.tree.selected = id.clone();
                    self.clamp_tree();
                    self.dirty = true;
                }
                self.tree_prefix = false;
                None
            }
            Action::TreePrefix => {
                self.tree_prefix = !self.tree_prefix;
                self.dirty = true;
                None
            }
            Action::TreePointer { index } => {
                let rows = self.tree.visible();
                if let Some((id, _)) = rows.get(index) {
                    self.tree.selected = id.clone();
                    let id = id.clone();
                    if let Some(node) = self.tree.find_mut(&id)
                        && !node.leaf
                    {
                        node.expanded = !node.expanded;
                        if node.expanded && node.children.is_empty() && self.connected {
                            self.pending_tree_children = Some(id);
                            self.status_message = "loading...".into();
                        }
                    }
                    self.tree.manual_scroll = false;
                    self.clamp_tree();
                    self.dirty = true;
                }
                None
            }
            Action::TreeViewportScroll(delta) => {
                let height = self.tree_height();
                self.tree.scroll_view(height, delta);
                self.dirty = true;
                None
            }
            Action::TreeScrollHorizontal(delta) => {
                let view_w = self.layout_rects().map_or(20, |rects| {
                    usize::from(rects.tree.width.saturating_sub(2)).max(1)
                });
                self.tree.scroll_horizontal(delta, view_w);
                self.dirty = true;
                None
            }
            Action::TreeToggle => {
                let id = self.tree.selected.clone();
                let loaded = self.tree_loaded.contains(&id);
                if let Some(node) = self.tree.find_mut(&id) {
                    let will_expand = !node.expanded;
                    node.expanded = will_expand;
                    let needs_load = will_expand && !node.leaf && !loaded;
                    if needs_load && self.connected {
                        self.pending_tree_children = Some(id.clone());
                        self.status_message = "loading...".into();
                    }
                }
                self.tree.manual_scroll = false;
                self.clamp_tree();
                self.dirty = true;
                None
            }
            Action::TreeFilterStart => {
                self.tree_filtering = true;
                self.tree.filter.clear();
                self.dirty = true;
                None
            }
            Action::TreeFilterChar(ch) => {
                if self.tree_filtering {
                    self.tree.filter.push(ch);
                    self.tree.selected = self
                        .tree
                        .visible()
                        .first()
                        .map(|(id, _)| id.clone())
                        .unwrap_or_default();
                    self.tree.top = 0;
                    self.tree.manual_scroll = false;
                    self.dirty = true;
                }
                None
            }
            Action::TreeFilterBackspace => {
                if self.tree_filtering {
                    self.tree.filter.pop();
                    self.tree.selected = self
                        .tree
                        .visible()
                        .first()
                        .map(|(id, _)| id.clone())
                        .unwrap_or_default();
                    self.tree.top = 0;
                    self.tree.manual_scroll = false;
                    self.dirty = true;
                }
                None
            }
            Action::TreeFilterSubmit => {
                self.tree_filtering = false;
                self.dirty = true;
                None
            }
            Action::TreeFilterCancel => {
                self.tree_filtering = false;
                self.tree.filter.clear();
                self.tree.selected = self
                    .tree
                    .visible()
                    .first()
                    .map(|(id, _)| id.clone())
                    .unwrap_or_default();
                self.tree.top = 0;
                self.tree.manual_scroll = false;
                self.dirty = true;
                None
            }
            Action::TreeRefresh => {
                if self.connected {
                    self.pending_tree_refresh = true;
                    self.status_message = "refreshing schema".into();
                    self.dirty = true;
                } else {
                    self.status_message = "not connected — cannot refresh schema".into();
                    self.dirty = true;
                }
                None
            }
            Action::TreeInsertSelect => {
                let selected = self.tree.selected.clone();
                let is_non_relation = self.tree_nodes.get(&selected).is_some_and(|node| {
                    !matches!(
                        node.kind,
                        pgx_db::catalog::NodeKind::Table
                            | pgx_db::catalog::NodeKind::View
                            | pgx_db::catalog::NodeKind::MatView
                    )
                });
                if is_non_relation {
                    self.status_message = "select a table or view to insert SELECT".into();
                } else if let Some(sql) = self.tree.insert_select_sql(&selected) {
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
                    self.status_message = "SELECT inserted".into();
                }
                self.dirty = true;
                None
            }
            Action::TreeDetail => {
                if self.connected && !self.tree.selected.is_empty() {
                    self.pending_tree_detail = Some(self.tree.selected.clone());
                    self.status_message = "loading detail".into();
                    self.dirty = true;
                }
                None
            }
            Action::PickerOpenHistory => {
                let items: Vec<PickerItem> = self
                    .history
                    .for_connection(&self.connection_identity)
                    .into_iter()
                    .map(|entry| PickerItem {
                        label: entry.sql.chars().take(60).collect(),
                        value: entry.sql.clone(),
                        preview: format!(
                            "{} ms, {}",
                            entry.duration_ms,
                            if entry.success { "ok" } else { "failed" }
                        ),
                        hint: "Enter".into(),
                    })
                    .collect();
                self.picker.set_items(items, "history");
                self.picker.open = true;
                self.picker_mode = PickerMode::History;
                self.dirty = true;
                None
            }
            Action::PickerOpenSnippets => {
                let items: Vec<PickerItem> = self
                    .snippets
                    .names()
                    .into_iter()
                    .map(|name| PickerItem {
                        label: name.to_owned(),
                        value: self
                            .snippets
                            .get(name)
                            .map(|snippet| snippet.body.clone())
                            .unwrap_or_default(),
                        preview: self
                            .snippets
                            .get(name)
                            .map(|snippet| snippet.body.clone())
                            .unwrap_or_default(),
                        hint: "Enter".into(),
                    })
                    .collect();
                if items.is_empty() {
                    self.status_message = "no snippets — :snippet add <name> <sql>".into();
                    self.dirty = true;
                    return None;
                }
                self.picker.set_items(items, "snippets");
                self.picker.open = true;
                self.picker_mode = PickerMode::Snippets;
                self.dirty = true;
                None
            }
            Action::PickerOpenCommands => {
                let mut items = vec![
                    command_item("run_selection", "run selection", "Space r · run selection"),
                    command_item("run_buffer", "run buffer", "Space R · run whole buffer"),
                    command_item("cancel", "cancel query", "Ctrl-c · cancel running query"),
                    command_item("new_tab", "new tab", "Space n · create editor tab"),
                    command_item("close_tab", "close tab", "Space w · close active tab"),
                    command_item(
                        "recent_files",
                        "recent files",
                        ":open · reopen a recent SQL file",
                    ),
                    command_item(
                        "schema_graph",
                        "schema graph",
                        "Alt-5 · open schema graph tab",
                    ),
                    command_item("schema_tree", "schema tree", "Space t · focus schema tree"),
                    command_item(
                        "schema_edge_labels",
                        "schema: toggle edge labels",
                        "e · show FK labels on graph edges",
                    ),
                    command_item(
                        "schema_layout",
                        "schema: toggle layout",
                        "v · layered <-> grid graph layout",
                    ),
                    command_item(
                        "schema_focus",
                        "schema: cycle focus mode",
                        "c · all / connected / schema",
                    ),
                    command_item("history", "history page", "Alt-2 · open history page"),
                    command_item(
                        "connections",
                        "connections",
                        "Alt-3 · open connections page",
                    ),
                    command_item("settings", "settings", "Alt-4 · open settings page"),
                    command_item("snippets", "snippets picker", "Space s · insert snippet"),
                    command_item("format_sql", "format SQL", ":format · format active buffer"),
                    command_item(
                        "columns",
                        "column visibility",
                        "c · toggle columns in results",
                    ),
                    command_item("pin_result", "pin result", "p · save result snapshot"),
                    command_item(
                        "pinned_results",
                        "pinned results",
                        ":pinned · browse pinned results",
                    ),
                    command_item("themes", "theme gallery", ":themes · live preview"),
                    command_item(
                        "designs",
                        "design directions",
                        ":design · choose beacon, atrium or velvet",
                    ),
                    command_item("plans", "query plans", ":plans · saved EXPLAIN plans"),
                    command_item(
                        "compare_plans",
                        "compare plans",
                        ":compare-plans · diff last two plans",
                    ),
                    command_item(
                        "lineage",
                        "show lineage",
                        ":lineage · tables/columns touched",
                    ),
                    command_item(
                        "commit_edits",
                        "commit staged edits",
                        ":commit-edits · apply inline edits",
                    ),
                    command_item(
                        "rollback_edits",
                        "rollback staged edits",
                        ":rollback-edits · discard edits",
                    ),
                    command_item(
                        "history_picker",
                        "history picker",
                        "Browse and insert previous queries",
                    ),
                    command_item("theme_next", "next theme", "Cycle built-in themes"),
                    command_item(
                        "maximize",
                        "maximize pane",
                        "Ctrl-w z · maximize / restore active pane",
                    ),
                    command_item(
                        "expanded",
                        "toggle expanded results",
                        "Space x · \\x expanded rows",
                    ),
                    command_item(
                        "fold_result",
                        "fold / unfold result block",
                        "z · collapse active result in stacked view",
                    ),
                    command_item("freeze", "toggle freeze column", "f · freeze column 0"),
                    command_item(
                        "zebra",
                        "toggle zebra stripes",
                        "Alternate row background in results",
                    ),
                    command_item(
                        "row_numbers",
                        "toggle row numbers",
                        "r · sticky row-number gutter",
                    ),
                    command_item(
                        "filter_only",
                        "toggle row filter",
                        "F · show only rows matching / query",
                    ),
                    command_item("copy_tsv", "copy as TSV", "Clipboard TSV"),
                    command_item("copy_json", "copy as JSON", "Clipboard JSON array"),
                    command_item("copy_md", "copy as Markdown", "Clipboard Markdown table"),
                    command_item(
                        "copy_sql",
                        "copy as SQL INSERT",
                        "Clipboard INSERT statements",
                    ),
                    command_item("export_csv", "export CSV", "Space e · export results"),
                    command_item(
                        "export_dialog",
                        "export dialog",
                        ":export · choose format/path",
                    ),
                    command_item(
                        "copy_wizard",
                        "copy wizard",
                        ":copywizard · CSV/TSV mapping preview",
                    ),
                    command_item(
                        "snippets_manager",
                        "snippet manager",
                        ":snippets manage · create/edit/delete",
                    ),
                    command_item(
                        "keymap_editor",
                        "keymap editor",
                        ":keymap · rebind keys in UI",
                    ),
                    command_item(
                        "macro_manager",
                        "macro manager",
                        ":macro · record/replay SQL",
                    ),
                    command_item("schema_diff", "schema diff", ":diff <conn-a> <conn-b>"),
                    command_item(
                        "sort_reset",
                        "restore original order",
                        "S · undo client-side sort",
                    ),
                    command_item("export_tsv", "export TSV", "Write export.tsv"),
                    command_item("export_json", "export JSON", "Write export.json"),
                    command_item("export_md", "export Markdown", "Write export.md"),
                    command_item("export_sql", "export SQL", "Write export.sql"),
                    command_item("pager", "pager", "Space p · open results pager"),
                    command_item(
                        "messages_panel",
                        "messages / notifications inbox",
                        "Switch results panel to MESSAGES",
                    ),
                    command_item(
                        "notifications_clear",
                        "clear notifications",
                        "Clear NOTIFY inbox",
                    ),
                    command_item("refresh", "refresh schema", "r · reload schema tree/graph"),
                    command_item("help", "help", "? · searchable help"),
                    command_item("quit", "quit", "q · quit pgx"),
                ];
                // Dynamic: theme entries.
                for name in [
                    "vscode",
                    "petrol",
                    "terminal",
                    "nord",
                    "tokyo",
                    "catppuccin",
                ] {
                    items.push(PickerItem {
                        label: format!("theme: {name}"),
                        value: format!("theme:{name}"),
                        preview: format!("Switch theme to {name}"),
                        hint: String::new(),
                    });
                }
                // Dynamic: settings rows.
                for (index, name) in pgx_ui::pages::setting_names().into_iter().enumerate() {
                    items.push(PickerItem {
                        label: format!("settings: {name}"),
                        value: format!("setting:{index}"),
                        preview: "Jump to this row in Settings".into(),
                        hint: String::new(),
                    });
                }
                // Dynamic: saved connections.
                for entry in self.connections.entries() {
                    items.push(PickerItem {
                        label: format!("connect: {}", entry.name),
                        value: format!("conn:{}", entry.name),
                        preview: format!(
                            "{}@{}:{}/{}",
                            entry.user, entry.host, entry.port, entry.dbname
                        ),
                        hint: String::new(),
                    });
                }
                // Dynamic: editor tabs.
                for (index, tab) in self.tabs.tabs.iter().enumerate() {
                    items.push(PickerItem {
                        label: format!("tab: {} {}", index + 1, tab.name),
                        value: format!("tab:{index}"),
                        preview: "Switch to editor tab".into(),
                        hint: String::new(),
                    });
                }
                // Dynamic: current-scope history entries (recent 30).
                for entry in self.history_filtered().into_iter().take(30) {
                    let label: String = entry.sql.chars().take(50).collect();
                    items.push(PickerItem {
                        label: format!("query: {label}"),
                        value: format!("insert:{}", entry.sql),
                        preview: format!(
                            "history · {}{}· {} ms",
                            entry.connection,
                            if entry.pinned { " · pinned " } else { " · " },
                            entry.duration_ms
                        ),
                        hint: String::new(),
                    });
                }
                // Recents first, then context-relevant groups, then the rest.
                let mut ordered: Vec<PickerItem> = Vec::new();
                let mut used: Vec<String> = Vec::new();
                for recent in &self.command_recents {
                    if let Some(item) = items.iter().find(|item| &item.value == recent)
                        && !used.contains(&item.value)
                    {
                        ordered.push(item.clone());
                        used.push(item.value.clone());
                    }
                }
                let context_prefix = match self.page {
                    Page::Settings => Some("setting:"),
                    Page::Connections => Some("conn:"),
                    Page::History => Some("insert:"),
                    Page::Schema => Some("schema_"),
                    Page::Sql => None,
                };
                if let Some(prefix) = context_prefix {
                    for item in &items {
                        if item.value.starts_with(prefix) && !used.contains(&item.value) {
                            ordered.push(item.clone());
                            used.push(item.value.clone());
                        }
                    }
                }
                if self.page == Page::Sql {
                    let preferred: &[&str] = match self.focus {
                        Pane::Results => &[
                            "copy_",
                            "export_",
                            "columns",
                            "pin_result",
                            "compare_plans",
                            "lineage",
                            "Pager",
                        ],
                        Pane::Editor => &["run_", "format_sql", "help", "snippets"],
                        Pane::Tree => &["schema_", "refresh", "lineage"],
                    };
                    for prefix in preferred {
                        for item in &items {
                            if item.value.starts_with(prefix) && !used.contains(&item.value) {
                                ordered.push(item.clone());
                                used.push(item.value.clone());
                            }
                        }
                    }
                }
                for item in items {
                    if !used.contains(&item.value) {
                        ordered.push(item);
                    }
                }
                self.picker.set_items(ordered, "commands");
                self.picker.open = true;
                self.picker_mode = PickerMode::Commands;
                self.dirty = true;
                None
            }
            Action::PickerChar(ch) => {
                if self.picker.open {
                    self.picker.push(ch);
                    self.dirty = true;
                }
                None
            }
            Action::PickerBackspace => {
                if self.picker.open {
                    self.picker.pop();
                    self.dirty = true;
                }
                None
            }
            Action::PickerMove(down) => {
                if self.picker.open {
                    self.picker.move_selection(down);
                    if self.picker_mode == PickerMode::Themes
                        && let Some(name) =
                            self.picker.selected_item().map(|item| item.value.clone())
                    {
                        self.theme = self.theme_by_name(&name);
                        self.theme_name = name;
                    }
                    if self.picker_mode == PickerMode::Designs
                        && let Some(name) =
                            self.picker.selected_item().map(|item| item.value.clone())
                        && let Some(design) = pgx_ui::design::get(&name)
                    {
                        self.preview_design(design);
                    }
                    self.dirty = true;
                }
                None
            }
            Action::PickerClick { index, accept } => {
                if self.picker.open && index < self.picker.matches.len() {
                    self.picker.selected = index;
                    if self.picker_mode == PickerMode::Themes
                        && let Some(name) =
                            self.picker.selected_item().map(|item| item.value.clone())
                    {
                        self.theme = self.theme_by_name(&name);
                        self.theme_name = name;
                    }
                    if self.picker_mode == PickerMode::Designs
                        && let Some(name) =
                            self.picker.selected_item().map(|item| item.value.clone())
                        && let Some(design) = pgx_ui::design::get(&name)
                    {
                        self.preview_design(design);
                    }
                    if accept {
                        self.reduce(Action::PickerAccept);
                        return None;
                    }
                    self.dirty = true;
                }
                None
            }
            Action::PickerAccept => {
                let mode = self.picker_mode;
                let picked = self.picker.selected_item().cloned();
                self.picker.close();
                self.picker_mode = PickerMode::None;
                match mode {
                    PickerMode::History => {
                        if let Some(item) = picked {
                            self.insert_text(&item.value);
                        }
                    }
                    PickerMode::Snippets => {
                        if let Some(name) = picked.map(|item| item.label)
                            && let Some(snippet) = self.snippets.get(&name)
                        {
                            let body = snippet.body.clone();
                            let names = snippet_placeholders(&body);
                            if names.is_empty() {
                                self.insert_text(&body);
                            } else {
                                self.command.clear();
                                self.mode = Mode::Command;
                                self.status_message = format!("fill {{{}}}", names[0]);
                                self.snippet_prompt = Some(SnippetPrompt {
                                    template: body,
                                    values: vec![String::new(); names.len()],
                                    names,
                                    index: 0,
                                });
                            }
                        }
                    }
                    PickerMode::Commands => {
                        if let Some(item) = picked {
                            let value = item.value.clone();
                            match value.as_str() {
                                "run_selection" => self.reduce(Action::Run(false)),
                                "run_buffer" => self.reduce(Action::Run(true)),
                                "cancel" => self.reduce(Action::CancelQuery),
                                "new_tab" => self.reduce(Action::TabCreate),
                                "close_tab" => self.reduce(Action::TabClose),
                                "recent_files" => self.reduce(Action::PickerOpenRecentFiles),
                                "schema_graph" => self.reduce(Action::SchemaMapOpen),
                                "schema_tree" => {
                                    self.reduce(Action::PageSwitch(Page::Sql));
                                    self.reduce(Action::Focus(Pane::Tree));
                                }
                                "schema_edge_labels" => {
                                    if self.page != Page::Schema {
                                        self.reduce(Action::SchemaMapOpen);
                                    }
                                    self.reduce(Action::SchemaMapToggleEdgeLabels);
                                }
                                "schema_layout" => {
                                    if self.page != Page::Schema {
                                        self.reduce(Action::SchemaMapOpen);
                                    }
                                    self.reduce(Action::SchemaMapToggleLayout);
                                }
                                "schema_focus" => {
                                    if self.page != Page::Schema {
                                        self.reduce(Action::SchemaMapOpen);
                                    }
                                    self.reduce(Action::SchemaMapCycleFocus);
                                }
                                "history" => self.reduce(Action::PageSwitch(Page::History)),
                                "connections" => self.reduce(Action::PageSwitch(Page::Connections)),
                                "settings" => self.reduce(Action::PageSwitch(Page::Settings)),
                                "snippets" => self.reduce(Action::PickerOpenSnippets),
                                "history_picker" => self.reduce(Action::PickerOpenHistory),
                                "format_sql" => self.format_sql_buffer(),
                                "columns" => self.reduce(Action::PickerOpenColumns),
                                "pin_result" => self.reduce(Action::GridPinResult),
                                "pinned_results" => self.reduce(Action::PickerOpenPinned),
                                "themes" => self.reduce(Action::PickerOpenThemes),
                                "designs" => self.reduce(Action::PickerOpenDesigns),
                                "plans" => self.reduce(Action::PickerOpenPlans),
                                "compare_plans" => self.reduce(Action::ComparePlans),
                                "lineage" => self.reduce(Action::ShowLineage),
                                "commit_edits" => self.reduce(Action::DataEditCommit),
                                "rollback_edits" => self.reduce(Action::DataEditRollback),
                                "theme_next" => {
                                    self.settings_selected = 0;
                                    self.toggle_settings_row();
                                }
                                "maximize" => self.reduce(Action::ToggleMaximize),
                                "expanded" => self.reduce(Action::GridToggleExpanded),
                                "fold_result" => self.reduce(Action::GridToggleCollapse),
                                "freeze" => self.reduce(Action::GridToggleFreeze),
                                "zebra" => {
                                    self.grid.zebra = !self.grid.zebra;
                                    self.status_message = format!(
                                        "zebra stripes: {}",
                                        if self.grid.zebra { "on" } else { "off" }
                                    );
                                    self.persist_settings();
                                }
                                "row_numbers" => self.reduce(Action::GridToggleRowNumbers),
                                "filter_only" => self.reduce(Action::GridToggleFilterOnly),
                                "copy_tsv" => {
                                    self.reduce(Action::GridCopyFormat(pgx_db::export::Format::Tsv))
                                }
                                "copy_json" => self
                                    .reduce(Action::GridCopyFormat(pgx_db::export::Format::Json)),
                                "copy_md" => self.reduce(Action::GridCopyFormat(
                                    pgx_db::export::Format::Markdown,
                                )),
                                "copy_sql" => {
                                    self.reduce(Action::GridCopyFormat(pgx_db::export::Format::Sql))
                                }
                                "export_csv" => {
                                    self.reduce(Action::GridExport(pgx_db::export::Format::Csv))
                                }
                                "export_dialog" => self
                                    .reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv)),
                                "copy_wizard" => self.reduce(Action::CopyWizardOpen),
                                "snippets_manager" => self.reduce(Action::SnippetManagerOpen),
                                "keymap_editor" => self.reduce(Action::KeymapEditorOpen),
                                "macro_manager" => self.reduce(Action::MacroManagerOpen),
                                "schema_diff" => {
                                    self.status_message =
                                        "usage: :diff <connection-a> <connection-b>".into();
                                }
                                "sort_reset" => self.reduce(Action::GridSortReset),
                                "export_tsv" => {
                                    self.reduce(Action::GridExport(pgx_db::export::Format::Tsv))
                                }
                                "export_json" => {
                                    self.reduce(Action::GridExport(pgx_db::export::Format::Json))
                                }
                                "export_md" => self
                                    .reduce(Action::GridExport(pgx_db::export::Format::Markdown)),
                                "export_sql" => {
                                    self.reduce(Action::GridExport(pgx_db::export::Format::Sql))
                                }
                                "pager" => self.reduce(Action::PagerOpen),
                                "messages_panel" => {
                                    self.reduce(Action::PanelSwitch(PanelTab::Output));
                                    self.reduce(Action::Focus(Pane::Results));
                                }
                                "notifications_clear" => self.reduce(Action::NotificationsClear),
                                "refresh" => self.reduce(Action::TreeRefresh),
                                "help" => self.reduce(Action::HelpOpen),
                                "quit" => self.reduce(Action::Quit),
                                _ if let Some(name) = value.strip_prefix("theme:") => {
                                    self.reduce(Action::SetTheme(name.to_owned()));
                                }
                                _ if let Some(index) = value.strip_prefix("tab:") => {
                                    if let Ok(index) = index.parse::<usize>() {
                                        self.reduce(Action::TabSwitch(index));
                                    }
                                }
                                _ if let Some(index) = value.strip_prefix("setting:") => {
                                    if let Ok(index) = index.parse::<usize>() {
                                        self.reduce(Action::PageSwitch(Page::Settings));
                                        self.reduce(Action::SettingsSelect(index));
                                    }
                                }
                                _ if let Some(name) = value.strip_prefix("conn:") => {
                                    if let Some(entry) = self.connections.get(name).cloned() {
                                        self.last_connection = Some(entry.name.clone());
                                        self.pending_connect_saved = Some(entry.clone());
                                        self.status_message = format!("connecting {}", entry.name);
                                        self.persist_settings();
                                    } else {
                                        self.status_message = format!("no connection: {name}");
                                    }
                                }
                                _ if let Some(sql) = value.strip_prefix("insert:") => {
                                    self.insert_text(sql);
                                    self.page = Page::Sql;
                                    self.focus = Pane::Editor;
                                    self.status_message = "inserted from history".into();
                                }
                                _ => {}
                            }
                            if value.len() <= 120 && !value.starts_with("insert:") {
                                self.command_recents.retain(|recent| recent != &value);
                                self.command_recents.insert(0, value);
                                self.command_recents.truncate(8);
                            }
                        }
                    }
                    PickerMode::Connections => {
                        if let Some(item) = picked
                            && let Some(entry) = self.connections.get(&item.value).cloned()
                        {
                            self.last_connection = Some(entry.name.clone());
                            self.pending_connect_saved = Some(entry.clone());
                            self.status_message = format!("connecting {}", entry.name);
                            self.persist_settings();
                        }
                    }
                    PickerMode::Columns => {
                        if let Some(item) = picked
                            && let Ok(index) = item.value.parse::<usize>()
                        {
                            let columns = self.first_set().map_or(0, |set| set.columns.len());
                            self.grid.toggle_column_hidden(index, columns);
                            self.clamp_grid();
                        }
                        self.open_column_picker();
                    }
                    PickerMode::Plans => {
                        if let Some(item) = picked
                            && let Ok(index) = item.value.parse::<usize>()
                            && let Some(plan) = self.saved_plans.get(index).cloned()
                        {
                            self.open_plan(&plan);
                        }
                    }
                    PickerMode::PinnedResults => {
                        if let Some(item) = picked
                            && let Ok(index) = item.value.parse::<usize>()
                            && let Some(pinned) = self.pinned_results.get(index).cloned()
                        {
                            self.results = pinned.sets;
                            self.result_index = 0;
                            self.grid.combined_scroll = 0;
                            self.grid.collapsed_sets.clear();
                            self.result_sql = pinned.result_sql;
                            self.grid.sort = None;
                            self.grid.original_rows = None;
                            self.grid.detail_mode = false;
                            self.grid.expanded = self.expanded_mode;
                            self.grid.inspecting = false;
                            self.grid.hidden_columns.clear();
                            self.grid.row = 0;
                            self.grid.col = 0;
                            self.grid.top = 0;
                            let columns = self.results.first().map_or(0, |set| set.columns.len());
                            self.grid.widths.clear();
                            if let Some(set) = self.results.get(self.result_index) {
                                self.grid.fit_widths(set);
                            } else {
                                self.grid.ensure_widths(columns);
                            }
                            self.apply_saved_widths();
                            self.clamp_grid();
                            self.status_message = format!("viewing {}", pinned.name);
                        }
                    }
                    PickerMode::Themes => {
                        if let Some(item) = picked {
                            let name = item.value;
                            self.theme = self.theme_by_name(&name);
                            self.theme_name = name.clone();
                            self.status_message = format!("theme: {name}");
                            self.persist_settings();
                        }
                        self.theme_preview_original = None;
                    }
                    PickerMode::Designs => {
                        self.design_preview_original = None;
                        if let Some(item) = picked {
                            self.apply_design(&item.value);
                        }
                    }
                    PickerMode::RecentFiles => {
                        if let Some(item) = picked {
                            self.open_file(&item.value);
                        }
                    }
                    PickerMode::None => {}
                }
                if matches!(
                    mode,
                    PickerMode::History | PickerMode::Snippets | PickerMode::RecentFiles
                ) && self.page != Page::Sql
                {
                    self.page = Page::Sql;
                    self.focus = Pane::Editor;
                }
                self.dirty = true;
                None
            }
            Action::PickerCancel => {
                if self.picker_mode == PickerMode::Themes
                    && let Some(original) = self.theme_preview_original.take()
                {
                    self.theme = self.theme_by_name(&original);
                    self.theme_name = original.clone();
                    self.status_message = format!("theme: {original}");
                }
                if self.picker_mode == PickerMode::Designs
                    && let Some(original) = self.design_preview_original.take()
                {
                    self.restore_design_preview(original);
                }
                self.picker.close();
                self.picker_mode = PickerMode::None;
                self.dirty = true;
                None
            }
            other => Some(other),
        }
    }
}
