use super::*;

impl AppState {
    pub(super) fn apply_db_event(&mut self, event: DbEvent) {
        match event {
            DbEvent::Connected { label, identity } => {
                let same_target = self.connection_identity != "not connected"
                    && self.connection_identity == identity;
                let previous_identity = self.connection_identity.clone();
                if previous_identity != "not connected" && previous_identity != identity {
                    self.save_current_session();
                }
                self.connected = true;
                self.connecting = false;
                self.connect_started = None;
                self.connect_label.clear();
                self.pending_cancel_connect = false;
                self.notifications_unseen = 0;
                self.connection_lost = false;
                self.reconnect_remaining = 0;
                self.pending_reconnect = false;
                self.last_connected_at = Some(now_secs());
                self.connection_label = label;
                self.connection_identity = identity.clone();
                self.txn = "idle".into();
                self.status_message = "connected".into();
                self.running = false;
                self.streaming_result = false;
                self.cancel_flag = Arc::new(AtomicBool::new(false));
                self.pending_tree_refresh = true;
                self.pending_tree_detail = None;
                self.pending_tree_children = None;
                self.pending_graph_refresh = false;
                self.pending_catalog_refresh = false;
                self.snippet_prompt = None;
                self.pending_listen = None;
                self.notifications.clear();
                self.notify_filter.clear();
                self.notifications_filtering = false;
                self.pending_history = None;
                self.pending_confirm = None;
                self.pending_run = None;
                self.pending_export = None;
                self.clear_transient();
                self.context.close();
                self.error_caret = None;
                self.grid.inspecting = false;
                self.grid.detail_mode = false;
                self.grid_searching = false;
                // Schema tree, completion catalog and graph are connection-scoped.
                self.tree = TreeState::default();
                self.tree_nodes.clear();
                self.tree_loaded.clear();
                self.catalog = CatalogSnapshot::default();
                self.completion.close();
                self.schema_graph = Default::default();
                self.schema_map.selected = 0;
                self.schema_map.offset_x = 0;
                self.schema_map.offset_y = 0;
                self.schema_map.filter.clear();
                self.schema_map.filtering = false;
                self.schema_drag = None;
                self.schema_menu_target = None;
                self.history_scope_all = false;
                self.history_filtering = false;
                self.history_query.clear();
                self.history_selected = 0;
                self.history_top = 0;
                if self.page == Page::History {
                    self.clamp_history();
                }
                // Switching to a different target discards the previous DB's
                // results; a reconnect to the same target keeps them.
                if !same_target {
                    self.results.clear();
                    self.result_index = 0;
                    self.result_sql = None;
                    self.last_sql = None;
                    self.grid.row = 0;
                    self.grid.col = 0;
                    self.grid.top = 0;
                    self.grid.widths.clear();
                    self.grid.sort = None;
                    self.grid.original_rows = None;
                    self.grid.query.clear();
                    self.output_file = None;
                    self.grid.expanded = false;
                    self.expanded_mode = false;
                    if let Some(snapshot) = self.sessions.get(&identity).cloned() {
                        self.restore_session(&snapshot);
                        self.status_message = "connected · session restored".into();
                    }
                }
            }
            DbEvent::ResultChunk(chunk) if self.running => {
                if !self.streaming_result {
                    self.streaming_result = true;
                    let mut set = ResultSet::new(String::new(), std::time::Duration::ZERO);
                    set.columns = chunk.columns;
                    set.rows = chunk.rows;
                    set.truncated = chunk.truncated;
                    self.results = vec![set];
                    self.result_index = 0;
                    self.grid.sort = None;
                    self.grid.original_rows = None;
                    self.grid.detail_mode = false;
                    self.grid.hidden_columns.clear();
                    self.grid.row = 0;
                    self.grid.col = 0;
                    self.grid.top = 0;
                    self.grid.combined_scroll = 0;
                    self.grid.collapsed_sets.clear();
                    self.error_caret = None;
                    if let Some(set) = self.results.first() {
                        self.grid.fit_widths(set);
                    }
                    self.apply_saved_widths();
                } else if let Some(set) = self.results.get_mut(0) {
                    if set.columns.is_empty() && !chunk.columns.is_empty() {
                        set.columns = chunk.columns;
                    }
                    set.rows.extend(chunk.rows);
                    set.truncated = chunk.truncated;
                }
                self.clamp_grid();
                self.status_message = format!(
                    "fetching rows… {}{}",
                    chunk.row_count,
                    if chunk.truncated { "+" } else { "" }
                );
            }
            DbEvent::ResultChunk(_) => {}
            DbEvent::Results {
                sets,
                elapsed,
                txn,
                sql,
            } => {
                self.streaming_result = false;
                let ddl = sql.as_deref().is_some_and(crate::guard::is_schema_ddl);
                let rows: usize = sets.iter().map(|set| set.rows.len()).sum();
                self.record_history(elapsed, true, None, Some(rows));
                self.results = sets;
                self.result_index = 0;
                self.grid.sort = None;
                self.grid.original_rows = None;
                self.grid.detail_mode = false;
                self.grid.hidden_columns.clear();
                self.grid.row = 0;
                self.grid.col = 0;
                self.grid.top = 0;
                self.grid.combined_scroll = 0;
                self.grid.collapsed_sets.clear();
                if let Some(sql) = sql {
                    self.last_sql = Some(sql.clone());
                    self.result_sql = Some(sql);
                } else {
                    self.result_sql = None;
                }
                if let Some(set) = self.results.first() {
                    self.grid.fit_widths(set);
                }
                self.apply_saved_widths();
                self.clamp_grid();
                self.maybe_save_plan();
                self.error_caret = None;
                self.txn = txn_label(&txn);
                let commit_status = self.finish_data_edit_commit(true);
                self.status_message = commit_status.unwrap_or_else(|| self.run_status(elapsed));
                self.running = false;
                if ddl {
                    self.catalog = CatalogSnapshot::default();
                    self.completion.close();
                    self.pending_catalog_refresh = true;
                }
            }
            DbEvent::Error {
                message,
                position,
                buffer_start,
                txn,
            } => {
                self.streaming_result = false;
                self.record_history(
                    std::time::Duration::ZERO,
                    false,
                    Some(message.clone()),
                    None,
                );
                self.finish_data_edit_commit(false);
                self.results = vec![error_result_set(&message, std::time::Duration::ZERO)];
                self.result_index = 0;
                self.grid.combined_scroll = 0;
                self.grid.collapsed_sets.clear();
                self.result_sql = None;
                self.grid.sort = None;
                self.grid.original_rows = None;
                self.grid.detail_mode = false;
                self.grid.expanded = self.expanded_mode;
                self.grid.inspecting = false;
                self.grid.hidden_columns.clear();
                self.grid.row = 0;
                self.grid.col = 1;
                self.grid.top = 0;
                self.grid.widths = vec![6, 60];
                self.clamp_grid();
                self.error_caret = position.map(|offset| buffer_start + offset);
                let hint = pgx_db::error::suggestion(&message)
                    .map(|hint| format!(" · hint: {hint}"))
                    .unwrap_or_default();
                self.status_message = format!("query failed: {message}{hint}");
                self.txn = txn_label(&txn);
                self.running = false;
            }
            DbEvent::Cancelled => {
                self.streaming_result = false;
                self.finish_data_edit_commit(false);
                self.status_message = "cancelled".into();
                self.running = false;
            }
            DbEvent::Disconnected => {
                self.streaming_result = false;
                self.connected = false;
                self.connection_lost = true;
                self.reconnect_remaining = 5;
                self.status_message =
                    "connection lost — retry in 5s · Enter to reconnect now".into();
                self.running = false;
                self.history_selected = 0;
                self.history_top = 0;
                if self.page == Page::History {
                    self.clamp_history();
                }
            }
            DbEvent::CatalogSchemas(nodes) => {
                self.set_tree_roots(nodes);
                self.status_message = "schema loaded".into();
            }
            DbEvent::CatalogLoaded(nodes) => {
                self.tree_nodes = nodes
                    .into_iter()
                    .map(|node| (node.id.clone(), node))
                    .collect();
                self.rebuild_tree_from_catalog();
                self.rebuild_completion_snapshot();
                self.pending_catalog_refresh = false;
            }
            DbEvent::CatalogChildren { parent_id, nodes } => {
                self.apply_tree_children(&parent_id, nodes);
                self.tree_loaded.insert(parent_id);
                self.status_message = "schema expanded".into();
            }
            DbEvent::CatalogDetail { id: _, text } => {
                let display = if text.trim().is_empty() {
                    "(empty)".to_owned()
                } else {
                    text.clone()
                };
                let mut set = ResultSet::new("detail".into(), std::time::Duration::from_millis(0));
                set.columns = vec!["detail".into()];
                for line in display.lines() {
                    set.rows.push(vec![Some(line.to_owned())]);
                }
                if set.rows.is_empty() {
                    set.rows.push(vec![Some("(empty)".into())]);
                }
                self.results = vec![set];
                self.result_index = 0;
                self.grid.combined_scroll = 0;
                self.grid.collapsed_sets.clear();
                self.result_sql = None;
                self.grid.sort = None;
                self.grid.original_rows = None;
                self.grid.ensure_widths(1);
                self.grid.row = 0;
                self.grid.col = 0;
                self.grid.top = 0;
                // Render schema detail wrapped inside the results pane rather
                // than opening a separate full-screen view.
                self.grid.detail_mode = true;
                self.status_message = "detail loaded".into();
            }
            DbEvent::BatchDone {
                sets,
                elapsed,
                txn,
                vars,
                error,
                last_sql,
                cancelled,
                output_file,
            } => {
                self.streaming_result = false;
                let rows = if sets.is_empty() {
                    None
                } else {
                    Some(sets.iter().map(|set| set.rows.len()).sum())
                };
                let ddl = error.is_none()
                    && !cancelled
                    && last_sql.as_deref().is_some_and(crate::guard::is_schema_ddl);
                self.record_history(elapsed, error.is_none() && !cancelled, error.clone(), rows);
                self.vars = *vars;
                self.output_file = output_file;
                self.grid.null_text = self.vars.pset_null().to_owned();
                self.grid.border = self.vars.pset_border();
                let had_sql = last_sql.is_some();
                if let Some(sql) = last_sql {
                    self.last_sql = Some(sql.clone());
                    if !sets.is_empty() {
                        self.result_sql = Some(sql);
                    }
                }
                let mut sets = sets;
                let error_last = error.is_some();
                if let Some(message) = error.as_deref() {
                    sets.push(error_result_set(message, elapsed));
                }
                if !sets.is_empty() {
                    self.results = sets;
                    self.result_index = if error_last {
                        self.results.len().saturating_sub(1)
                    } else {
                        0
                    };
                    self.grid.sort = None;
                    self.grid.original_rows = None;
                    self.grid.detail_mode = false;
                    self.grid.inspecting = false;
                    self.grid.hidden_columns.clear();
                    self.grid.row = 0;
                    self.grid.col = if error_last { 1 } else { 0 };
                    self.grid.top = 0;
                    if !had_sql {
                        self.result_sql = None;
                    }
                    let columns = self
                        .results
                        .get(self.result_index)
                        .map_or(0, |set| set.columns.len());
                    self.grid.ensure_widths(columns);
                    if error_last && columns >= 2 {
                        self.grid.widths[0] = 6;
                        self.grid.widths[1] = 60;
                        self.grid.col = 1;
                    } else {
                        if let Some(set) = self.results.get(self.result_index) {
                            self.grid.fit_widths(set);
                        }
                        self.apply_saved_widths();
                    }
                    self.clamp_grid();
                }
                self.maybe_save_plan();
                self.error_caret = None;
                self.txn = txn_label(&txn);
                self.running = false;
                let commit_status = self.finish_data_edit_commit(error.is_none() && !cancelled);
                self.status_message = if let Some(status) = commit_status {
                    status
                } else if cancelled {
                    "cancelled".into()
                } else {
                    match error {
                        Some(message) => {
                            let hint = pgx_db::error::suggestion(&message)
                                .map(|hint| format!(" · hint: {hint}"))
                                .unwrap_or_default();
                            format!("query failed: {message}{hint}")
                        }
                        None => self.run_status(elapsed),
                    }
                };
                if ddl {
                    self.catalog = CatalogSnapshot::default();
                    self.completion.close();
                    self.pending_catalog_refresh = true;
                }
            }
            DbEvent::WatchUpdate { sets, elapsed, txn } => {
                self.streaming_result = false;
                self.results = sets;
                self.result_index = 0;
                self.grid.combined_scroll = 0;
                self.grid.collapsed_sets.clear();
                self.result_sql = None;
                self.grid.detail_mode = false;
                if let Some(set) = self.results.first() {
                    self.grid.fit_widths(set);
                    self.clamp_grid();
                }
                self.txn = txn_label(&txn);
                self.status_message = format!("watching · {}", self.run_status(elapsed));
            }
            DbEvent::ExportDone { ok, message } => {
                self.status_message = if ok {
                    message
                } else {
                    format!("export failed: {message}")
                };
            }
            DbEvent::CopyDone { ok, message } => {
                self.copy_running = false;
                self.pending_cancel_copy = false;
                self.status_message = if ok {
                    message.clone()
                } else {
                    format!("copy failed: {message}")
                };
                self.toasts
                    .show(&format!("copy: {message}"), if ok { 10 } else { 25 });
            }
            DbEvent::ConnTestResult { name, ok, message } => {
                self.status_message = if ok {
                    format!("connection {name}: ok ({message})")
                } else {
                    format!("connection {name}: failed — {message}")
                };
                self.toasts
                    .show(&self.status_message.clone(), if ok { 10 } else { 25 });
            }
            DbEvent::SchemaDiff { ok, text } => {
                if ok {
                    self.pager.open(&text);
                    self.status_message = "schema diff".into();
                } else {
                    self.status_message = format!("schema diff failed: {text}");
                    self.toasts.show(&self.status_message.clone(), 25);
                }
            }
            DbEvent::EditRequest { text } => {
                self.running = false;
                self.pending_edit = Some(text);
                self.status_message = "editing".into();
            }
            DbEvent::SetExpanded(value) => {
                let expanded = value.unwrap_or(!self.grid.expanded);
                self.grid.expanded = expanded;
                self.expanded_mode = expanded;
            }
            DbEvent::Quit => {
                self.running = false;
                self.request_quit();
            }
            DbEvent::ReconnectRequest(url) => {
                self.running = false;
                self.pending_connect = Some(url);
                self.status_message = "connecting".into();
            }
            DbEvent::SchemaGraph(graph) => {
                self.schema_graph = *graph;
                self.pending_graph_refresh = false;
                self.schema_map.clamp(self.schema_graph.tables.len());
                self.schema_map.normalize_selection(&self.schema_graph);
                if self.page == Page::Schema {
                    self.focus_schema_view();
                    self.status_message = "schema graph".into();
                }
            }
            DbEvent::Notify { channel, payload } => {
                let viewing_inbox = self.page == Page::Sql
                    && self.focus == Pane::Results
                    && self.panel_tab == PanelTab::Output;
                if !viewing_inbox {
                    self.notifications_unseen = self.notifications_unseen.saturating_add(1);
                }
                self.toasts.show(&format!("{channel}: {payload}"), 15);
                self.notifications.push(NotifyMessage { channel, payload });
                if self.notifications.len() > 200 {
                    let drop = self.notifications.len() - 200;
                    self.notifications.drain(0..drop);
                }
            }
            DbEvent::Notice { severity, message } => {
                let channel = if severity.is_empty() {
                    "NOTICE".to_owned()
                } else {
                    severity.to_ascii_uppercase()
                };
                let viewing_inbox = self.page == Page::Sql
                    && self.focus == Pane::Results
                    && self.panel_tab == PanelTab::Output;
                if !viewing_inbox {
                    self.notifications_unseen = self.notifications_unseen.saturating_add(1);
                }
                self.status_message = format!("{channel}: {message}");
                self.toasts.show(&format!("{channel}: {message}"), 15);
                self.notifications.push(NotifyMessage {
                    channel,
                    payload: message,
                });
                if self.notifications.len() > 200 {
                    let drop = self.notifications.len() - 200;
                    self.notifications.drain(0..drop);
                }
            }
        }
        self.dirty = true;
    }

    pub(super) fn set_tree_roots(&mut self, nodes: Vec<CatalogNode>) {
        self.tree_nodes.clear();
        self.tree_loaded.clear();
        let mut roots = Vec::new();
        for node in nodes {
            roots.push(Self::catalog_to_tree(&node));
            self.tree_nodes.insert(node.id.clone(), node.clone());
        }
        self.rebuild_completion_snapshot();
        self.tree.set_roots(roots);
        if let Some(first) = self.tree.visible().first() {
            self.tree.selected = first.0.clone();
        }
        self.tree.top = 0;
    }

    pub(super) fn apply_tree_children(&mut self, parent_id: &str, nodes: Vec<CatalogNode>) {
        let mut children = Vec::new();
        for node in nodes {
            children.push(Self::catalog_to_tree(&node));
            self.tree_nodes.insert(node.id.clone(), node.clone());
        }
        self.rebuild_completion_snapshot();
        if let Some(parent) = self.tree.find_mut(parent_id) {
            parent.children = children;
            parent.expanded = true;
        }
        self.clamp_tree();
    }

    /// Rebuild the schema forest from the bulk completion catalog so `/`
    /// filtering searches every loaded relation and column, not only nodes
    /// the user expanded by hand. Expanded flags and selection survive.
    pub(super) fn rebuild_tree_from_catalog(&mut self) {
        fn collect_expanded(nodes: &[TreeNode], out: &mut HashSet<String>) {
            for node in nodes {
                if node.expanded {
                    out.insert(node.id.clone());
                }
                collect_expanded(&node.children, out);
            }
        }
        fn build(
            node: &CatalogNode,
            by_parent: &HashMap<Option<String>, Vec<CatalogNode>>,
            expanded: &HashSet<String>,
        ) -> TreeNode {
            let children = by_parent
                .get(&Some(node.id.clone()))
                .map(|list| {
                    list.iter()
                        .map(|child| build(child, by_parent, expanded))
                        .collect()
                })
                .unwrap_or_default();
            TreeNode {
                id: node.id.clone(),
                label: node.label.clone(),
                leaf: !node.has_children,
                expanded: expanded.contains(&node.id),
                children,
            }
        }
        let mut expanded = HashSet::new();
        collect_expanded(&self.tree.roots, &mut expanded);
        let mut by_parent: HashMap<Option<String>, Vec<CatalogNode>> = HashMap::new();
        for node in self.tree_nodes.values() {
            by_parent
                .entry(node.parent.clone())
                .or_default()
                .push(node.clone());
        }
        for list in by_parent.values_mut() {
            list.sort_by(|a, b| a.id.cmp(&b.id));
        }
        let roots = by_parent
            .get(&None)
            .map(|list| {
                list.iter()
                    .map(|node| {
                        // Bulk schemas already carry all direct children.
                        self.tree_loaded.insert(node.id.clone());
                        build(node, &by_parent, &expanded)
                    })
                    .collect()
            })
            .unwrap_or_default();
        self.tree.set_roots(roots);
        let visible = self.tree.visible();
        if !visible.iter().any(|(id, _)| id == &self.tree.selected) {
            self.tree.selected = visible
                .first()
                .map(|(id, _)| id.clone())
                .unwrap_or_default();
        }
        self.tree.top = 0;
    }

    /// Rebuild the completion snapshot from every node loaded so far.
    /// Cheap: only loaded nodes are candidates until deeper loads land.
    pub(super) fn rebuild_completion_snapshot(&mut self) {
        let nodes: Vec<CatalogNode> = self.tree_nodes.values().cloned().collect();
        self.catalog = CatalogSnapshot::from_nodes(&nodes);
        self.completion_key = None;
    }

    pub(super) fn catalog_to_tree(node: &CatalogNode) -> TreeNode {
        let label = match node.kind {
            pgx_db::catalog::NodeKind::Index => format!("{} (index)", node.label),
            pgx_db::catalog::NodeKind::Constraint => format!("{} (constraint)", node.label),
            pgx_db::catalog::NodeKind::Trigger => format!("{} (trigger)", node.label),
            _ => node.label.clone(),
        };
        TreeNode {
            id: node.id.clone(),
            label,
            leaf: !node.has_children,
            expanded: false,
            children: Vec::new(),
        }
    }
}
