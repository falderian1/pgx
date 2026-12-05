use pgx_db::{catalog::CatalogNode, exec::DbEvent, grid, meta::Vars, result::ResultSet, splitter};
use pgx_edit::{
    command::{self, AwaitChar, Command},
    editor::EditorState,
    keymap::{Key, Keymap},
    mode::Mode as EditorMode,
    motion::Motion,
};
use pgx_ui::layout::{LayoutState, Pane};
use pgx_ui::results::GridState;
use pgx_ui::tree::{TreeNode, TreeState};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Command,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Mode::Normal => "normal",
            Mode::Command => "command",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunRequest {
    pub sql: String,
    pub start: usize,
}

#[derive(Debug, Clone)]
pub enum Action {
    Focus(Pane),
    PanePrefix,
    SetMode(Mode),
    CommandInsert(char),
    CommandBackspace,
    CommandClear,
    CommandSubmit,
    ResizeTree(f32),
    ResizeEditor(f32),
    EditorKey(Key),
    EditorScroll(i16),
    EditorPointer { index: usize, extend: bool },
    EditorCommand(Command),
    SpacePrefix,
    Run(bool),
    CancelQuery,
    Reconnect,
    DbEvent(DbEvent),
    GridMove { drow: i32, dcol: i32 },
    GridGoto(bool),
    GridColumn(bool),
    GridSort,
    GridPrefix,
    GridSearchStart,
    GridSearchChar(char),
    GridSearchBackspace,
    GridSearchSubmit,
    GridCancel,
    GridToggleExpanded,
    GridToggleFreeze,
    GridPointer { row: usize, col: usize },
    GridResize { col: usize, delta: i16 },
    GridCopyCell,
    GridCopyRow,
    GridInspect(bool),
    TreeMove { down: bool },
    TreeGoto { end: bool },
    TreePrefix,
    TreePointer { index: usize },
    TreeToggle,
    TreeFilterStart,
    TreeFilterChar(char),
    TreeFilterBackspace,
    TreeFilterSubmit,
    TreeFilterCancel,
    TreeRefresh,
    TreeInsertSelect,
    TreeDetail,
    Redraw,
    Tick,
    ForcePanic,
    Quit,
}

#[derive(Debug)]
pub struct AppState {
    pub focus: Pane,
    pub mode: Mode,
    pub command: String,
    pub layout: LayoutState,
    pub editor: EditorState,
    pub keymap: Keymap,
    pub key_prefix: Vec<Key>,
    pub await_char: Option<AwaitChar>,
    pub pane_prefix: bool,
    pub space_prefix: bool,
    pub connected: bool,
    pub connection_lost: bool,
    pub connection_label: String,
    pub running: bool,
    pub txn: String,
    pub status_message: String,
    pub results: Vec<ResultSet>,
    pub grid: GridState,
    pub grid_prefix: bool,
    pub grid_searching: bool,
    pub pending_clipboard: Option<String>,
    pub error_caret: Option<usize>,
    pub pending_run: Option<RunRequest>,
    pub pending_connect: Option<String>,
    pub vars: Vars,
    pub tree: TreeState,
    pub tree_filtering: bool,
    pub tree_prefix: bool,
    pub tree_nodes: HashMap<String, CatalogNode>,
    pub pending_tree_refresh: bool,
    pub pending_tree_detail: Option<String>,
    pub pending_tree_children: Option<String>,
    pub dirty: bool,
    pub quit: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            focus: Pane::Editor,
            mode: Mode::Normal,
            command: String::new(),
            layout: LayoutState::default(),
            editor: EditorState::new("-- pgx\nselect 1;\n"),
            keymap: Keymap::normal(),
            key_prefix: Vec::new(),
            await_char: None,
            pane_prefix: false,
            space_prefix: false,
            connected: false,
            connection_lost: false,
            connection_label: "not connected".into(),
            running: false,
            txn: "idle".into(),
            status_message: "ready".into(),
            results: Vec::new(),
            grid: GridState::default(),
            grid_prefix: false,
            grid_searching: false,
            pending_clipboard: None,
            error_caret: None,
            pending_run: None,
            pending_connect: None,
            vars: Vars::default(),
            tree: TreeState::default(),
            tree_filtering: false,
            tree_prefix: false,
            tree_nodes: HashMap::new(),
            pending_tree_refresh: false,
            pending_tree_detail: None,
            pending_tree_children: None,
            dirty: true,
            quit: false,
        }
    }
}

impl AppState {
    /// Pure reducer: every input becomes an Action, UI state is mutated here only.
    pub fn reduce(&mut self, action: Action) {
        match action {
            Action::Focus(pane) => {
                self.focus = pane;
                self.pane_prefix = false;
                self.dirty = true;
            }
            Action::PanePrefix => {
                self.pane_prefix = !self.pane_prefix;
                self.dirty = true;
            }
            Action::SetMode(mode) => {
                self.mode = mode;
                self.dirty = true;
            }
            Action::CommandInsert(ch) => {
                if self.mode == Mode::Command {
                    self.command.push(ch);
                    self.dirty = true;
                }
            }
            Action::CommandBackspace => {
                if self.mode == Mode::Command {
                    self.command.pop();
                    self.dirty = true;
                }
            }
            Action::CommandClear => {
                if self.mode == Mode::Command {
                    self.command.clear();
                    self.dirty = true;
                }
            }
            Action::CommandSubmit => {
                if self.mode == Mode::Command {
                    let command = self.command.trim().to_owned();
                    self.command.clear();
                    self.mode = Mode::Normal;
                    if command == "q" || command == "quit" {
                        self.quit = true;
                    } else if let Some(url) = command.strip_prefix("connect ") {
                        self.pending_connect = Some(url.trim().to_owned());
                        self.status_message = "connecting".into();
                    }
                    self.dirty = true;
                }
            }
            Action::ResizeTree(width) => {
                self.layout.tree_width = width.clamp(0.12, 0.45);
                self.dirty = true;
            }
            Action::ResizeEditor(height) => {
                self.layout.editor_height = height.clamp(0.20, 0.70);
                self.dirty = true;
            }
            Action::GridMove { drow, dcol } => {
                self.grid.row = (self.grid.row as i32 + drow).max(0) as usize;
                self.grid.col = (self.grid.col as i32 + dcol).max(0) as usize;
                self.clamp_grid();
                self.dirty = true;
            }
            Action::GridGoto(end) => {
                let rows = self.first_set().map_or(0, |set| set.rows.len());
                self.grid.row = if end { rows.saturating_sub(1) } else { 0 };
                self.grid.top = self.grid.row;
                self.dirty = true;
            }
            Action::GridColumn(end) => {
                let columns = self.first_set().map_or(0, |set| set.columns.len());
                self.grid.col = if end { columns.saturating_sub(1) } else { 0 };
                self.dirty = true;
            }
            Action::GridSort => {
                let columns = self.first_set().map_or(0, |set| set.columns.len());
                if columns > 0 {
                    let descending = self
                        .grid
                        .sort
                        .is_some_and(|(column, desc)| column == self.grid.col && desc);
                    self.grid.sort = Some((self.grid.col, !descending));
                    if let Some(set) = self.results.first_mut() {
                        grid::sort_rows(&mut set.rows, self.grid.col, !descending);
                    }
                    self.status_message = "sorted".into();
                    self.dirty = true;
                }
            }
            Action::GridPrefix => {
                self.grid_prefix = !self.grid_prefix;
                self.dirty = true;
            }
            Action::GridSearchStart => {
                self.grid_searching = true;
                self.dirty = true;
            }
            Action::GridSearchChar(ch) => {
                if self.grid_searching {
                    self.grid.query.push(ch);
                    self.dirty = true;
                }
            }
            Action::GridSearchBackspace => {
                if self.grid_searching {
                    self.grid.query.pop();
                    self.dirty = true;
                }
            }
            Action::GridSearchSubmit => {
                self.grid_searching = false;
                let matches = self
                    .first_set()
                    .map(|set| grid::matching_rows(&set.rows, &self.grid.query))
                    .unwrap_or_default();
                if let Some(first) = matches.first() {
                    self.grid.row = *first;
                    self.grid.top = *first;
                }
                self.status_message = format!("{} matches", matches.len());
                self.dirty = true;
            }
            Action::GridCancel => {
                self.grid_searching = false;
                self.grid_prefix = false;
                self.grid.inspecting = false;
                self.grid.query.clear();
                self.dirty = true;
            }
            Action::GridToggleExpanded => {
                self.grid.expanded = !self.grid.expanded;
                self.grid.inspecting = false;
                self.dirty = true;
            }
            Action::GridToggleFreeze => {
                self.grid.frozen = !self.grid.frozen;
                self.dirty = true;
            }
            Action::GridPointer { row, col } => {
                self.grid.row = row;
                self.grid.col = col;
                self.clamp_grid();
                self.dirty = true;
            }
            Action::GridResize { col, delta } => {
                if let Some(width) = self.grid.widths.get_mut(col) {
                    *width = (*width as i32 + delta as i32).clamp(6, 80) as usize;
                    self.dirty = true;
                }
            }
            Action::GridCopyCell => {
                if let Some(value) = self.grid_cell() {
                    self.pending_clipboard = Some(value);
                    self.status_message = "cell copied".into();
                    self.dirty = true;
                }
            }
            Action::GridCopyRow => {
                if let Some(set) = self.first_set() {
                    let row = &set.rows[self.grid.row.min(set.rows.len().saturating_sub(1))];
                    let joined = row
                        .iter()
                        .map(|value| value.clone().unwrap_or_else(|| "null".into()))
                        .collect::<Vec<_>>()
                        .join(",");
                    self.pending_clipboard = Some(joined);
                    self.status_message = "row copied".into();
                    self.dirty = true;
                }
            }
            Action::GridInspect(open) => {
                self.grid.inspecting = open;
                self.dirty = true;
            }
            Action::TreeMove { down } => {
                if down {
                    self.tree.move_down();
                } else {
                    self.tree.move_up();
                }
                self.tree.clamp(20);
                self.dirty = true;
            }
            Action::TreeGoto { end } => {
                let rows = self.tree.visible();
                if let Some((id, _)) = if end { rows.last() } else { rows.first() } {
                    self.tree.selected = id.clone();
                    self.tree.clamp(20);
                    self.dirty = true;
                }
                self.tree_prefix = false;
            }
            Action::TreePrefix => {
                self.tree_prefix = !self.tree_prefix;
                self.dirty = true;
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
                    self.tree.clamp(20);
                    self.dirty = true;
                }
            }
            Action::TreeToggle => {
                let id = self.tree.selected.clone();
                if let Some(node) = self.tree.find_mut(&id) {
                    let will_expand = !node.expanded;
                    node.expanded = will_expand;
                    let needs_load = will_expand && node.children.is_empty() && !node.leaf;
                    if needs_load && self.connected {
                        self.pending_tree_children = Some(id.clone());
                        self.status_message = "loading...".into();
                    }
                }
                self.tree.clamp(20);
                self.dirty = true;
            }
            Action::TreeFilterStart => {
                self.tree_filtering = true;
                self.tree.filter.clear();
                self.dirty = true;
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
                    self.dirty = true;
                }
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
                    self.dirty = true;
                }
            }
            Action::TreeFilterSubmit => {
                self.tree_filtering = false;
                self.dirty = true;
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
                self.dirty = true;
            }
            Action::TreeRefresh => {
                if self.connected {
                    self.pending_tree_refresh = true;
                    self.status_message = "refreshing schema".into();
                    self.dirty = true;
                }
            }
            Action::TreeInsertSelect => {
                if let Some(sql) = self.tree.insert_select_sql(&self.tree.selected) {
                    command::apply(&mut self.editor, Command::InsertText(sql));
                    self.status_message = "SELECT inserted".into();
                    self.dirty = true;
                }
            }
            Action::TreeDetail => {
                if self.connected && !self.tree.selected.is_empty() {
                    self.pending_tree_detail = Some(self.tree.selected.clone());
                    self.status_message = "loading detail".into();
                    self.dirty = true;
                }
            }
            Action::SpacePrefix => {
                self.space_prefix = !self.space_prefix;
                self.dirty = true;
            }
            Action::Run(whole) => {
                if self.connected && !self.running {
                    self.pending_run = Some(self.run_request(whole));
                    self.running = true;
                    self.status_message = "running".into();
                    self.dirty = true;
                }
            }
            Action::CancelQuery => {
                if self.running {
                    self.status_message = "cancelling".into();
                    self.dirty = true;
                } else {
                    self.quit = true;
                }
            }
            Action::Reconnect => {
                self.connection_lost = false;
                self.status_message = "reconnecting".into();
                self.dirty = true;
            }
            Action::DbEvent(event) => self.apply_db_event(event),
            Action::EditorKey(key) => self.editor_key(key),
            Action::EditorScroll(delta) => {
                let scroll = (self.editor.scroll as i32 + delta as i32).max(0) as usize;
                self.editor.scroll = scroll.min(self.editor.buffer.line_count());
                self.dirty = true;
            }
            Action::EditorPointer { index, extend } => {
                let selection = if extend {
                    self.editor.selection.with_head(index)
                } else {
                    pgx_edit::selection::Selection::point(index)
                };
                self.editor.set_selection(selection);
                self.editor.set_mode(EditorMode::Normal);
                self.dirty = true;
            }
            Action::EditorCommand(command) => {
                command::apply(&mut self.editor, command);
                self.dirty = true;
            }
            Action::Redraw | Action::Tick => self.dirty = true,
            Action::ForcePanic => self.dirty = true,
            Action::Quit => self.quit = true,
        }
    }

    fn first_set(&self) -> Option<&ResultSet> {
        self.results.first()
    }

    /// Status text after a run: row count, plus elapsed time when `\timing`
    /// is on (psql is silent about timing by default).
    fn run_status(&self, elapsed: std::time::Duration) -> String {
        let rows = self.first_set().map_or(0, |set| set.rows.len());
        if self.vars.timing() {
            format!("{rows} rows · {} ms", elapsed.as_millis())
        } else {
            format!("{rows} rows")
        }
    }

    fn clamp_grid(&mut self) {
        let rows = self.first_set().map_or(0, |set| set.rows.len());
        let columns = self.first_set().map_or(0, |set| set.columns.len());
        self.grid.clamp(rows, columns, 20);
    }

    fn grid_cell(&self) -> Option<String> {
        self.first_set().and_then(|set| {
            set.rows
                .get(self.grid.row)
                .and_then(|row| row.get(self.grid.col))
                .and_then(|cell| cell.clone())
        })
    }

    fn run_request(&self, whole: bool) -> RunRequest {
        let text = self.editor.buffer.text();
        if whole {
            return RunRequest {
                sql: text,
                start: 0,
            };
        }
        let (start, end) = self.editor.selection.range();
        if start < end {
            return RunRequest {
                sql: self.editor.buffer.slice(start, end),
                start,
            };
        }

        let head = self.editor.selection.head();
        let statement = splitter::split(&text)
            .into_iter()
            .find(|statement| {
                head >= statement.start && head < statement.start + statement.sql.chars().count()
            })
            .or_else(|| splitter::split(&text).into_iter().last());
        match statement {
            Some(statement) => RunRequest {
                sql: statement.sql,
                start: statement.start,
            },
            None => RunRequest {
                sql: text,
                start: 0,
            },
        }
    }

    fn apply_db_event(&mut self, event: DbEvent) {
        match event {
            DbEvent::Connected(label) => {
                self.connected = true;
                self.connection_lost = false;
                self.connection_label = label;
                self.status_message = "connected".into();
                self.pending_tree_refresh = true;
            }
            DbEvent::Results { sets, elapsed, txn } => {
                self.results = sets;
                if let Some(set) = self.results.first() {
                    self.grid.ensure_widths(set.columns.len());
                    self.clamp_grid();
                }
                self.error_caret = None;
                self.txn = txn;
                self.status_message = self.run_status(elapsed);
            }
            DbEvent::Error {
                message,
                position,
                buffer_start,
            } => {
                self.error_caret = position.map(|offset| buffer_start + offset);
                self.status_message = format!("query failed: {message}");
                self.txn = "failed".into();
            }
            DbEvent::Cancelled => {
                self.status_message = "cancelled".into();
            }
            DbEvent::Disconnected => {
                self.connected = false;
                self.connection_lost = true;
                self.status_message = "connection lost — Enter to reconnect".into();
            }
            DbEvent::CatalogSchemas(nodes) => {
                self.set_tree_roots(nodes);
                self.status_message = "schema loaded".into();
            }
            DbEvent::CatalogChildren { parent_id, nodes } => {
                self.apply_tree_children(&parent_id, nodes);
                self.status_message = "schema expanded".into();
            }
            DbEvent::CatalogDetail { id: _, text } => {
                let mut set = ResultSet::new("detail".into(), std::time::Duration::from_millis(0));
                set.columns = vec!["detail".into()];
                for line in text.lines() {
                    set.rows.push(vec![Some(line.to_owned())]);
                }
                if set.rows.is_empty() {
                    set.rows.push(vec![Some("(empty)".into())]);
                }
                self.results = vec![set];
                self.grid.ensure_widths(1);
                self.grid.row = 0;
                self.grid.col = 0;
                self.grid.top = 0;
                self.status_message = "detail loaded".into();
            }
            DbEvent::BatchDone {
                sets,
                elapsed,
                txn,
                vars,
                error,
            } => {
                self.vars = vars;
                if !sets.is_empty() {
                    self.results = sets;
                    if let Some(set) = self.results.first() {
                        self.grid.ensure_widths(set.columns.len());
                        self.clamp_grid();
                    }
                }
                self.error_caret = None;
                self.txn = txn;
                self.status_message = match error {
                    Some(message) => format!("query failed: {message}"),
                    None => self.run_status(elapsed),
                };
            }
            DbEvent::SetExpanded(value) => {
                self.grid.expanded = value.unwrap_or(!self.grid.expanded);
            }
            DbEvent::Quit => {
                self.quit = true;
            }
        }
        self.running = false;
        self.dirty = true;
    }

    fn set_tree_roots(&mut self, nodes: Vec<CatalogNode>) {
        self.tree_nodes.clear();
        let mut roots = Vec::new();
        for node in nodes {
            roots.push(Self::catalog_to_tree(&node));
            self.tree_nodes.insert(node.id.clone(), node);
        }
        self.tree.set_roots(roots);
        if let Some(first) = self.tree.visible().first() {
            self.tree.selected = first.0.clone();
        }
        self.tree.top = 0;
    }

    fn apply_tree_children(&mut self, parent_id: &str, nodes: Vec<CatalogNode>) {
        let mut children = Vec::new();
        for node in nodes {
            children.push(Self::catalog_to_tree(&node));
            self.tree_nodes.insert(node.id.clone(), node);
        }
        if let Some(parent) = self.tree.find_mut(parent_id) {
            parent.children = children;
            parent.expanded = true;
        }
        self.tree.clamp(20);
    }

    fn catalog_to_tree(node: &CatalogNode) -> TreeNode {
        TreeNode {
            id: node.id.clone(),
            label: node.label.clone(),
            leaf: !node.has_children,
            expanded: false,
            children: Vec::new(),
        }
    }

    fn editor_key(&mut self, key: Key) {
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
                Key::Esc => self.editor.set_mode(EditorMode::Normal),
                _ => {}
            }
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
            } else {
                command::apply(&mut self.editor, command);
            }
        } else if !self.keymap.is_prefix(&self.key_prefix) {
            self.key_prefix.clear();
        }
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, AppState, Mode};
    use pgx_ui::layout::Pane;

    #[test]
    fn focus_switches_and_clears_prefix() {
        let mut state = AppState::default();
        state.reduce(Action::PanePrefix);
        state.reduce(Action::Focus(Pane::Tree));
        assert_eq!(state.focus, Pane::Tree);
        assert!(!state.pane_prefix);
    }

    #[test]
    fn command_q_quits_and_resets_mode() {
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "q".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert!(state.quit);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.command.is_empty());
    }

    #[test]
    fn resize_is_clamped() {
        let mut state = AppState::default();
        state.reduce(Action::ResizeTree(5.0));
        state.reduce(Action::ResizeEditor(-1.0));
        assert_eq!(state.layout.tree_width, 0.45);
        assert_eq!(state.layout.editor_height, 0.20);
    }
}
