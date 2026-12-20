use pgx_db::{
    catalog::CatalogNode,
    completion::{CatalogSnapshot, CompletionKind, keyword_items},
    connections::{Connections, SavedConnection},
    exec::DbEvent,
    grid,
    history::{History, HistoryEntry, mask_secrets},
    meta::Vars,
    result::ResultSet,
    snippets::Snippets,
    splitter,
};
use pgx_edit::{
    command::{self, AwaitChar, Command},
    context::{self, Context},
    editor::EditorState,
    keymap::{Key, Keymap},
    mode::Mode as EditorMode,
    motion::Motion,
};
use pgx_ui::completion::CompletionState;
use pgx_ui::layout::{LayoutState, Pane};
use pgx_ui::pages::{CONN_NAME, CONN_SAVE_ROW, CONN_URL, ConnectionForm, Page, PanelTab};
use pgx_ui::picker::{PickerItem, PickerState};

fn command_item(value: &str, label: &str, preview: &str) -> PickerItem {
    PickerItem {
        label: label.to_owned(),
        value: value.to_owned(),
        preview: preview.to_owned(),
    }
}
use pgx_ui::results::GridState;
use pgx_ui::tabs::TabsState;
use pgx_ui::tree::{TreeNode, TreeState};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Debug, Clone)]
pub struct ExportRequest {
    pub sql: String,
    pub path: String,
    pub format: pgx_db::export::Format,
}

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
    FocusCycle(bool),
    PanePrefix,
    ToggleMaximize,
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
    RunConfirmed,
    HelpOpen,
    HelpClose,
    HelpScroll(isize),
    HelpGoto(bool),
    HelpSearchStart,
    HelpSearchChar(char),
    HelpSearchBackspace,
    HelpSearchSubmit,
    HelpSearchCancel,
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
    GridNextMatch(bool),
    GridCancel,
    GridToggleExpanded,
    GridToggleFreeze,
    GridPointer { row: usize, col: usize },
    GridResize { col: usize, delta: i16 },
    GridCopyCell,
    GridCopyRow,
    GridExport(pgx_db::export::Format),
    ResultMove(i32),
    PagerOpen,
    ConnInfo,
    PagerClose,
    PagerScroll(isize),
    PagerGoto(bool),
    PagerWrap,
    PagerSearchStart,
    PagerSearchChar(char),
    PagerSearchBackspace,
    PagerSearchSubmit,
    PagerSearchCancel,
    PagerNextMatch(bool),
    GridInspect(bool),
    ContextOpen { x: u16, y: u16 },
    ContextMove(bool),
    ContextSelect(usize),
    ContextAccept,
    ContextClose,
    EditorSelectWord(usize),
    SetTheme(String),
    ExportTo(pgx_db::export::Format, String),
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
    PickerOpenHistory,
    PickerOpenSnippets,
    PickerOpenCommands,
    PickerChar(char),
    PickerBackspace,
    PickerMove(bool),
    PickerAccept,
    PickerCancel,
    SchemaMapOpen,
    SchemaMapClose,
    SchemaMapPan { dx: i16, dy: i16 },
    SchemaMapZoom(i8),
    SchemaMapReset,
    SchemaMapFit,
    SchemaMapDrag { x: u16, y: u16 },
    SchemaMapDragEnd,
    SchemaContextOpen { x: u16, y: u16, table: usize },
    SchemaMapSelect(usize),
    SchemaMapStep(i32),
    SchemaMapSelectEdge(bool),
    SchemaMapFilterStart,
    SchemaMapFilterChar(char),
    SchemaMapFilterBackspace,
    SchemaMapFilterSubmit,
    SchemaMapFilterCancel,
    SchemaMapQuery,
    TabCreate,
    TabSwitch(usize),
    TabClose,
    PageSwitch(Page),
    PanelSwitch(PanelTab),
    HistoryMove(bool),
    HistorySelect(usize),
    HistoryOpen,
    HistoryCopy,
    HistoryToggleScope,
    HistoryFilterStart,
    HistoryFilterChar(char),
    HistoryFilterBackspace,
    HistoryFilterSubmit,
    HistoryFilterCancel,
    SettingsMove(bool),
    SettingsSelect(usize),
    SettingsToggle,
    SettingsAdjust(i32),
    ConnMove(bool),
    ConnSelect(usize),
    ConnConnect,
    ConnNew,
    ConnEdit,
    ConnDelete,
    ConnFormMove(bool),
    ConnFormSelect(usize),
    ConnFormStartTyping,
    ConnFormStopTyping,
    ConnFormChar(char),
    ConnFormText(String),
    ConnFormBackspace,
    ConnFormSave,
    ConnFormCancel,
    MouseDown,
    ReplaceBuffer(String),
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
    /// Active result set when one run returns several statements.
    pub result_index: usize,
    pub grid: GridState,
    pub grid_prefix: bool,
    pub grid_searching: bool,
    pub pending_clipboard: Option<String>,
    pub error_caret: Option<usize>,
    pub pending_run: Option<RunRequest>,
    pub pending_history: Option<RunRequest>,
    pub pending_confirm: Option<RunRequest>,
    /// Last SQL the user ran (for `\g` / `\gx` and `\watch`).
    pub last_sql: Option<String>,
    /// SQL that produced the currently displayed result sets, if applicable.
    pub result_sql: Option<String>,
    /// Set by cancellation to stop loops such as `\watch`.
    pub cancel_flag: Arc<AtomicBool>,
    /// Full-result COPY export waiting for the main loop to spawn.
    pub pending_export: Option<ExportRequest>,
    /// Buffer text to hand to `$EDITOR` from the main loop.
    pub pending_edit: Option<String>,
    /// Session-level `\o` redirection target.
    pub output_file: Option<PathBuf>,
    pub read_only: bool,
    pub pending_read_only: Option<bool>,
    pub help_open: bool,
    pub help_scroll: usize,
    pub help_filter: String,
    pub help_searching: bool,
    pub pending_listen: Option<Vec<String>>,
    pub toasts: pgx_ui::toast::ToastState,
    pub pending_connect: Option<String>,
    pub pending_cancel: bool,
    pub vars: Vars,
    pub tree: TreeState,
    pub tree_filtering: bool,
    pub tree_prefix: bool,
    pub editor_searching: bool,
    pub editor_search: String,
    pub tree_nodes: HashMap<String, CatalogNode>,
    /// Nodes whose children were fetched or bulk-loaded completely.
    pub tree_loaded: HashSet<String>,
    pub pending_tree_refresh: bool,
    pub pending_tree_detail: Option<String>,
    pub pending_tree_children: Option<String>,
    pub schema_graph: pgx_db::schema_graph::SchemaGraph,
    pub schema_map: pgx_ui::schema_map::SchemaMapState,
    pub pending_graph_refresh: bool,
    pub schema_drag: Option<(u16, u16)>,
    pub schema_menu_target: Option<usize>,
    pub completion: CompletionState,
    pub catalog: CatalogSnapshot,
    pub history: History,
    pub history_path: Option<PathBuf>,
    pub picker: PickerState,
    pub picker_mode: PickerMode,
    pub tabs: TabsState,
    pub theme: pgx_ui::theme::Theme,
    pub theme_name: String,
    pub context: pgx_ui::context_menu::ContextMenu,
    pub last_click: Option<(std::time::Instant, u16, u16)>,
    pub snippets: Snippets,
    pub pager: pgx_ui::pager::PagerState,
    pub page: Page,
    pub panel_tab: PanelTab,
    pub confirm_dangerous: bool,
    pub history_selected: usize,
    pub history_top: usize,
    pub history_query: String,
    pub history_filtering: bool,
    /// When false, the History page only shows entries from the active DB.
    pub history_scope_all: bool,
    pub settings_selected: usize,
    pub connections: Connections,
    pub connections_path: Option<PathBuf>,
    pub conn_selected: usize,
    pub conn_form: Option<ConnectionForm>,
    pub conn_confirm_delete: bool,
    pub pending_connect_saved: Option<SavedConnection>,
    pub dirty: bool,
    pub quit: bool,
    /// First quit request with an open transaction was warned; next one quits.
    pub quit_pending: bool,
    /// Last known terminal size, used to keep the editor cursor visible.
    pub term_size: (u16, u16),
}

/// Which picker is open: query history or snippets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickerMode {
    #[default]
    None,
    History,
    Snippets,
    Commands,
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
            result_index: 0,
            grid: GridState::default(),
            grid_prefix: false,
            grid_searching: false,
            pending_clipboard: None,
            error_caret: None,
            pending_run: None,
            pending_history: None,
            pending_confirm: None,
            last_sql: None,
            result_sql: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            pending_export: None,
            pending_edit: None,
            output_file: None,
            read_only: false,
            pending_read_only: None,
            help_open: false,
            help_scroll: 0,
            help_filter: String::new(),
            help_searching: false,
            pending_listen: None,
            toasts: pgx_ui::toast::ToastState::default(),
            pending_connect: None,
            pending_cancel: false,
            vars: Vars::default(),
            tree: TreeState::default(),
            tree_filtering: false,
            tree_prefix: false,
            editor_searching: false,
            editor_search: String::new(),
            tree_nodes: HashMap::new(),
            tree_loaded: HashSet::new(),
            pending_tree_refresh: false,
            pending_tree_detail: None,
            pending_tree_children: None,
            schema_graph: pgx_db::schema_graph::SchemaGraph::default(),
            schema_map: pgx_ui::schema_map::SchemaMapState::default(),
            pending_graph_refresh: false,
            schema_drag: None,
            schema_menu_target: None,
            completion: CompletionState::default(),
            catalog: CatalogSnapshot::default(),
            history: History::default(),
            history_path: History::default_path(),
            picker: PickerState::default(),
            picker_mode: PickerMode::None,
            tabs: {
                let mut tabs = TabsState::default();
                tabs.create();
                tabs
            },
            snippets: Snippets::default(),
            theme: pgx_ui::theme::Theme::default(),
            theme_name: "vscode".into(),
            context: pgx_ui::context_menu::ContextMenu::default(),
            last_click: None,
            pager: pgx_ui::pager::PagerState::default(),
            page: Page::Sql,
            panel_tab: PanelTab::Results,
            confirm_dangerous: true,
            history_selected: 0,
            history_top: 0,
            history_query: String::new(),
            history_filtering: false,
            history_scope_all: false,
            settings_selected: 0,
            connections: Connections::default(),
            connections_path: Connections::default_path(),
            conn_selected: 0,
            conn_form: None,
            conn_confirm_delete: false,
            pending_connect_saved: None,
            dirty: true,
            quit: false,
            quit_pending: false,
            term_size: (100, 40),
        }
    }
}

impl AppState {
    /// Pure reducer: every input becomes an Action, UI state is mutated here only.
    pub fn reduce(&mut self, action: Action) {
        let follow_cursor = !matches!(action, Action::EditorScroll(_));
        if !matches!(action, Action::Quit | Action::Tick | Action::Redraw) {
            self.quit_pending = false;
        }
        match action {
            Action::Focus(pane) => {
                self.focus = pane;
                if self.layout.maximized.is_some_and(|max| max != pane) {
                    self.layout.maximized = None;
                }
                self.clear_transient();
                self.dirty = true;
            }
            Action::FocusCycle(back) => {
                self.layout.maximized = None;
                self.focus = match (self.focus, back) {
                    (Pane::Tree, false) => Pane::Editor,
                    (Pane::Editor, false) => Pane::Results,
                    (Pane::Results, false) => Pane::Tree,
                    (Pane::Tree, true) => Pane::Results,
                    (Pane::Editor, true) => Pane::Tree,
                    (Pane::Results, true) => Pane::Editor,
                };
                self.clear_transient();
                self.dirty = true;
            }
            Action::MouseDown => {
                self.clear_transient();
                self.dirty = true;
            }
            Action::PanePrefix => {
                self.pane_prefix = !self.pane_prefix;
                self.dirty = true;
            }
            Action::ToggleMaximize => {
                if self.page == Page::Sql {
                    if self.layout.maximized == Some(self.focus) {
                        self.layout.maximized = None;
                        self.status_message = "restored layout".into();
                    } else {
                        self.layout.maximized = Some(self.focus);
                        self.status_message = format!("maximized {}", self.focus.label());
                    }
                    self.dirty = true;
                }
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
                    self.submit_command(&command);
                    self.dirty = true;
                }
            }
            Action::ResizeTree(width) => {
                self.layout.tree_width = width.clamp(0.12, 0.45);
                self.dirty = true;
            }
            Action::ResizeEditor(width) => {
                self.layout.editor_width = width.clamp(0.25, 0.75);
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
                self.clamp_grid();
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
                    if let Some(set) = self.results.get_mut(self.result_index) {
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
                self.grid.query.clear();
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
                    self.clamp_grid();
                }
                self.status_message = format!("{} matches", matches.len());
                self.dirty = true;
            }
            Action::GridNextMatch(forward) => {
                let matches = self
                    .first_set()
                    .map(|set| grid::matching_rows(&set.rows, &self.grid.query))
                    .unwrap_or_default();
                if matches.is_empty() {
                    self.status_message = "no matches".into();
                    self.dirty = true;
                    return;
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
            }
            Action::GridCancel => {
                self.grid_searching = false;
                self.grid_prefix = false;
                self.grid.inspecting = false;
                self.grid.query.clear();
                self.dirty = true;
            }
            Action::GridToggleExpanded => {
                if self.first_set().is_none() {
                    self.status_message = "no results yet — run a query first".into();
                } else {
                    self.grid.expanded = !self.grid.expanded;
                    self.grid.inspecting = false;
                }
                self.dirty = true;
            }
            Action::GridToggleFreeze => {
                if self.first_set().is_none() {
                    self.status_message = "no results yet — run a query first".into();
                } else {
                    self.grid.frozen = !self.grid.frozen;
                }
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
                if let Some(set) = self.first_set()
                    && let Some(row) = set.rows.get(self.grid.row)
                    && let Some(cell) = row.get(self.grid.col)
                {
                    match cell {
                        Some(value) => {
                            self.pending_clipboard = Some(value.clone());
                            self.status_message = "cell copied".into();
                        }
                        None => {
                            self.pending_clipboard = Some(self.grid.null_text.clone());
                            self.status_message = "NULL cell".into();
                        }
                    }
                    self.dirty = true;
                }
            }
            Action::GridCopyRow => {
                if let Some(set) = self.first_set().filter(|set| !set.rows.is_empty()) {
                    let row = &set.rows[self.grid.row.min(set.rows.len() - 1)];
                    let joined = row
                        .iter()
                        .map(|value| value.clone().unwrap_or_else(|| "null".into()))
                        .collect::<Vec<_>>()
                        .join(",");
                    self.pending_clipboard = Some(joined);
                    self.status_message = "row copied".into();
                } else {
                    self.status_message = "no row to copy".into();
                }
                self.dirty = true;
            }
            Action::GridInspect(open) => {
                self.grid.inspecting = open;
                self.dirty = true;
            }
            Action::GridExport(format) => {
                let path = format!("export.{}", format.extension());
                self.start_export(format, path);
            }
            Action::ExportTo(format, path) => self.start_export(format, path),
            Action::ResultMove(delta) => {
                let count = self.results.len();
                if count > 1 {
                    let current = self.result_index.min(count - 1) as i32;
                    let next = (current + delta).rem_euclid(count as i32) as usize;
                    if next != self.result_index {
                        self.result_index = next;
                        self.grid.row = 0;
                        self.grid.top = 0;
                        self.grid.col = 0;
                        self.grid.sort = None;
                        self.clamp_grid();
                        self.status_message = format!("result {}/{}", next + 1, count);
                    }
                } else {
                    self.status_message = "only one result set".into();
                }
                self.dirty = true;
            }
            Action::SetTheme(name) => {
                self.theme = pgx_ui::theme::Theme::builtin(&name);
                self.theme_name = name.clone();
                self.status_message = format!("theme: {name}");
                self.dirty = true;
            }
            Action::ContextOpen { x, y } => {
                self.schema_menu_target = None;
                self.context.show(
                    x,
                    y,
                    vec![
                        pgx_ui::context_menu::Item {
                            id: "copy_cell",
                            label: "copy cell",
                        },
                        pgx_ui::context_menu::Item {
                            id: "copy_row",
                            label: "copy row",
                        },
                        pgx_ui::context_menu::Item {
                            id: "inspect",
                            label: "inspect cell",
                        },
                        pgx_ui::context_menu::Item {
                            id: "export",
                            label: "export CSV",
                        },
                    ],
                );
                self.dirty = true;
            }
            Action::ContextMove(down) => {
                self.context.move_selection(down);
                self.dirty = true;
            }
            Action::ContextSelect(index) => {
                if self.context.open && !self.context.items.is_empty() {
                    self.context.selected = index.min(self.context.items.len() - 1);
                }
                self.dirty = true;
            }
            Action::ContextAccept => {
                let id = self.context.selected_id();
                let target = self.schema_menu_target.take();
                self.context.close();
                match id {
                    Some("copy_cell") => self.reduce(Action::GridCopyCell),
                    Some("copy_row") => self.reduce(Action::GridCopyRow),
                    Some("inspect") => self.reduce(Action::GridInspect(true)),
                    Some("export") => self.reduce(Action::GridExport(pgx_db::export::Format::Csv)),
                    Some("schema_query") => self.reduce(Action::SchemaMapQuery),
                    Some("schema_copy_table") => {
                        if let Some(table) = target.and_then(|i| self.schema_graph.tables.get(i)) {
                            let name = format!("{}.{}", table.schema, table.name);
                            self.pending_clipboard = Some(name);
                            self.status_message = "copied table name".into();
                        }
                    }
                    Some("schema_copy_select") => {
                        if let Some(table) = target.and_then(|i| self.schema_graph.tables.get(i)) {
                            let sql = format!(
                                "SELECT * FROM {}.{} LIMIT 100;",
                                quote_identifier(&table.schema),
                                quote_identifier(&table.name)
                            );
                            self.pending_clipboard = Some(sql);
                            self.status_message = "copied SELECT".into();
                        }
                    }
                    Some("schema_filter") => self.reduce(Action::SchemaMapFilterStart),
                    _ => {}
                }
                self.dirty = true;
            }
            Action::ContextClose => {
                self.context.close();
                self.schema_menu_target = None;
                self.dirty = true;
            }
            Action::EditorSelectWord(index) => {
                let text = self.editor.buffer.text();
                let chars: Vec<char> = text.chars().collect();
                if chars.is_empty() {
                    return;
                }
                let index = index.min(chars.len() - 1);
                let is_word = |ch: char| ch.is_alphanumeric() || ch == '_';
                if is_word(chars[index]) {
                    let mut start = index;
                    while start > 0 && is_word(chars[start - 1]) {
                        start -= 1;
                    }
                    let mut end = index;
                    while end < chars.len() && is_word(chars[end]) {
                        end += 1;
                    }
                    self.editor.set_selection(pgx_edit::selection::Selection {
                        anchor: start,
                        head: end,
                    });
                    self.editor.set_mode(EditorMode::Normal);
                    self.dirty = true;
                }
            }
            Action::PagerOpen => {
                // Page the current results pane content.
                let text = self.results_text();
                if text.trim().is_empty() {
                    self.status_message = "nothing to page — run a query first".into();
                    self.dirty = true;
                    return;
                }
                self.pager.open(&text);
                self.status_message = "pager open".into();
                self.dirty = true;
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
            }
            Action::PagerClose => {
                self.pager.close();
                self.status_message.clear();
                self.dirty = true;
            }
            Action::PagerScroll(delta) => {
                if self.pager.open {
                    self.pager.scroll(delta, self.pager_window_param());
                    self.dirty = true;
                }
            }
            Action::PagerGoto(end) => {
                if self.pager.open {
                    self.pager.goto(end, self.pager_window_param());
                    self.dirty = true;
                }
            }
            Action::PagerWrap => {
                if self.pager.open {
                    self.pager.wrap = !self.pager.wrap;
                    self.dirty = true;
                }
            }
            Action::PagerSearchStart => {
                if self.pager.open {
                    self.pager.searching = true;
                    self.pager.query.clear();
                    self.dirty = true;
                }
            }
            Action::PagerSearchChar(ch) => {
                if self.pager.open && self.pager.searching {
                    self.pager.query.push(ch);
                    self.dirty = true;
                }
            }
            Action::PagerSearchBackspace => {
                if self.pager.open && self.pager.searching {
                    self.pager.query.pop();
                    self.dirty = true;
                }
            }
            Action::PagerSearchSubmit => {
                if self.pager.open && self.pager.searching {
                    let count = self.pager.search(&self.pager.query.clone());
                    self.pager.searching = false;
                    self.pager.status = format!("{count} matches");
                    self.dirty = true;
                }
            }
            Action::PagerSearchCancel => {
                if self.pager.open && self.pager.searching {
                    self.pager.searching = false;
                    self.pager.query.clear();
                    self.dirty = true;
                }
            }
            Action::PagerNextMatch(forward) => {
                if self.pager.open {
                    self.pager.next_match(forward);
                    self.dirty = true;
                }
            }
            Action::TreeMove { down } => {
                if down {
                    self.tree.move_down();
                } else {
                    self.tree.move_up();
                }
                self.clamp_tree();
                self.dirty = true;
            }
            Action::TreeGoto { end } => {
                let rows = self.tree.visible();
                if let Some((id, _)) = if end { rows.last() } else { rows.first() } {
                    self.tree.selected = id.clone();
                    self.clamp_tree();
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
                    self.clamp_tree();
                    self.dirty = true;
                }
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
                self.clamp_tree();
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
                } else {
                    self.status_message = "not connected — cannot refresh schema".into();
                    self.dirty = true;
                }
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
            }
            Action::TreeDetail => {
                if self.connected && !self.tree.selected.is_empty() {
                    self.pending_tree_detail = Some(self.tree.selected.clone());
                    self.status_message = "loading detail".into();
                    self.dirty = true;
                }
            }
            Action::PickerOpenHistory => {
                let items: Vec<PickerItem> = self
                    .history
                    .for_connection(&self.connection_label)
                    .into_iter()
                    .map(|entry| PickerItem {
                        label: entry.sql.chars().take(60).collect(),
                        value: entry.sql.clone(),
                        preview: format!(
                            "{} ms, {}",
                            entry.duration_ms,
                            if entry.success { "ok" } else { "failed" }
                        ),
                    })
                    .collect();
                self.picker.set_items(items, "history");
                self.picker.open = true;
                self.picker_mode = PickerMode::History;
                self.dirty = true;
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
                    })
                    .collect();
                if items.is_empty() {
                    self.status_message = "no snippets — add them to snippets.toml".into();
                    self.dirty = true;
                    return;
                }
                self.picker.set_items(items, "snippets");
                self.picker.open = true;
                self.picker_mode = PickerMode::Snippets;
                self.dirty = true;
            }
            Action::PickerOpenCommands => {
                let items = vec![
                    command_item("run_selection", "run selection", "Space r · run selection"),
                    command_item("run_buffer", "run buffer", "Space R · run whole buffer"),
                    command_item("cancel", "cancel query", "Ctrl-c · cancel running query"),
                    command_item("new_tab", "new tab", "Space n · create editor tab"),
                    command_item("close_tab", "close tab", "Space w · close active tab"),
                    command_item(
                        "schema_graph",
                        "schema graph",
                        "Alt-5 · open schema graph tab",
                    ),
                    command_item("schema_tree", "schema tree", "Space t · focus schema tree"),
                    command_item("history", "history page", "Alt-2 · open history page"),
                    command_item(
                        "connections",
                        "connections",
                        "Alt-3 · open connections page",
                    ),
                    command_item("settings", "settings", "Alt-4 · open settings page"),
                    command_item("snippets", "snippets picker", "Space s · insert snippet"),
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
                    command_item("freeze", "toggle freeze column", "f · freeze column 0"),
                    command_item(
                        "zebra",
                        "toggle zebra stripes",
                        "Alternate row background in results",
                    ),
                    command_item("export_csv", "export CSV", "Space e · export results"),
                    command_item("pager", "pager", "Space p · open results pager"),
                    command_item("refresh", "refresh schema", "r · reload schema tree/graph"),
                    command_item("help", "help", "? · searchable help"),
                    command_item("quit", "quit", "q · quit pgx"),
                ];
                self.picker.set_items(items, "commands");
                self.picker.open = true;
                self.picker_mode = PickerMode::Commands;
                self.dirty = true;
            }
            Action::PickerChar(ch) => {
                if self.picker.open {
                    self.picker.push(ch);
                    self.dirty = true;
                }
            }
            Action::PickerBackspace => {
                if self.picker.open {
                    self.picker.pop();
                    self.dirty = true;
                }
            }
            Action::PickerMove(down) => {
                if self.picker.open {
                    self.picker.move_selection(down);
                    self.dirty = true;
                }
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
                            self.insert_text(&body);
                        }
                    }
                    PickerMode::Commands => {
                        if let Some(item) = picked {
                            match item.value.as_str() {
                                "run_selection" => self.reduce(Action::Run(false)),
                                "run_buffer" => self.reduce(Action::Run(true)),
                                "cancel" => self.reduce(Action::CancelQuery),
                                "new_tab" => self.reduce(Action::TabCreate),
                                "close_tab" => self.reduce(Action::TabClose),
                                "schema_graph" => self.reduce(Action::SchemaMapOpen),
                                "schema_tree" => {
                                    self.reduce(Action::PageSwitch(Page::Sql));
                                    self.reduce(Action::Focus(Pane::Tree));
                                }
                                "history" => self.reduce(Action::PageSwitch(Page::History)),
                                "connections" => self.reduce(Action::PageSwitch(Page::Connections)),
                                "settings" => self.reduce(Action::PageSwitch(Page::Settings)),
                                "snippets" => self.reduce(Action::PickerOpenSnippets),
                                "history_picker" => self.reduce(Action::PickerOpenHistory),
                                "theme_next" => {
                                    self.settings_selected = 0;
                                    self.toggle_settings_row();
                                }
                                "maximize" => self.reduce(Action::ToggleMaximize),
                                "expanded" => self.reduce(Action::GridToggleExpanded),
                                "freeze" => self.reduce(Action::GridToggleFreeze),
                                "zebra" => {
                                    self.grid.zebra = !self.grid.zebra;
                                    self.status_message = format!(
                                        "zebra stripes: {}",
                                        if self.grid.zebra { "on" } else { "off" }
                                    );
                                }
                                "export_csv" => {
                                    self.reduce(Action::GridExport(pgx_db::export::Format::Csv))
                                }
                                "pager" => self.reduce(Action::PagerOpen),
                                "refresh" => self.reduce(Action::TreeRefresh),
                                "help" => self.reduce(Action::HelpOpen),
                                "quit" => self.reduce(Action::Quit),
                                _ => {}
                            }
                        }
                    }
                    PickerMode::None => {}
                }
                if matches!(mode, PickerMode::History | PickerMode::Snippets)
                    && self.page != Page::Sql
                {
                    self.page = Page::Sql;
                    self.focus = Pane::Editor;
                }
                self.dirty = true;
            }
            Action::PickerCancel => {
                self.picker.close();
                self.picker_mode = PickerMode::None;
                self.dirty = true;
            }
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
            }
            Action::SchemaMapClose => {
                self.page = Page::Sql;
                self.schema_map.filtering = false;
                self.schema_drag = None;
                self.schema_menu_target = None;
                self.status_message.clear();
                self.dirty = true;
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
            }
            Action::SchemaMapDragEnd => {
                self.schema_drag = None;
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
                                id: "schema_copy_select",
                                label: "copy SELECT",
                            },
                            pgx_ui::context_menu::Item {
                                id: "schema_filter",
                                label: "filter graph",
                            },
                        ],
                    );
                    self.dirty = true;
                }
            }
            Action::SchemaMapPan { dx, dy } => {
                if self.page == Page::Schema {
                    self.schema_map.offset_x = (self.schema_map.offset_x + dx as i32).max(0);
                    self.schema_map.offset_y = (self.schema_map.offset_y + dy as i32).max(0);
                    self.clamp_schema_view();
                    self.dirty = true;
                }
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
            }
            Action::SchemaMapReset => {
                if self.page == Page::Schema {
                    self.schema_map.offset_x = 0;
                    self.schema_map.offset_y = 0;
                    self.clamp_schema_view();
                    self.dirty = true;
                }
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
            }
            Action::SchemaMapStep(direction) => {
                if self.page == Page::Schema && direction != 0 {
                    self.schema_map
                        .select_next(direction > 0, &self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
            }
            Action::SchemaMapSelectEdge(end) => {
                if self.page == Page::Schema {
                    self.schema_map.select_edge(end, &self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
            }
            Action::SchemaMapFilterStart => {
                if self.page == Page::Schema {
                    self.schema_map.filtering = true;
                    self.schema_map.filter.clear();
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
            }
            Action::SchemaMapFilterChar(ch) => {
                if self.page == Page::Schema && self.schema_map.filtering {
                    self.schema_map.filter.push(ch);
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
            }
            Action::SchemaMapFilterBackspace => {
                if self.page == Page::Schema && self.schema_map.filtering {
                    self.schema_map.filter.pop();
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
            }
            Action::SchemaMapFilterSubmit => {
                if self.page == Page::Schema {
                    self.schema_map.filtering = false;
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
            }
            Action::SchemaMapFilterCancel => {
                if self.page == Page::Schema {
                    self.schema_map.filtering = false;
                    self.schema_map.filter.clear();
                    self.schema_map.normalize_selection(&self.schema_graph);
                    self.focus_schema_view();
                    self.dirty = true;
                }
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
            }
            Action::TabCreate => {
                self.sync_active_tab();
                self.tabs.create();
                self.load_active_tab();
                self.focus = Pane::Editor;
                self.status_message = "tab created".into();
                self.dirty = true;
            }
            Action::TabSwitch(index) => {
                if index >= self.tabs.len() {
                    self.status_message = format!("no tab {} — Space n creates one", index + 1);
                    self.dirty = true;
                    return;
                }
                if index != self.tabs.active {
                    self.sync_active_tab();
                    self.tabs.switch(index);
                    self.load_active_tab();
                    self.focus = Pane::Editor;
                    self.dirty = true;
                }
                self.status_message = format!("tab {}/{}", index + 1, self.tabs.len());
                self.dirty = true;
            }
            Action::TabClose => {
                self.tabs.close_active();
                self.load_active_tab();
                self.status_message = "tab closed".into();
                self.dirty = true;
            }
            Action::PageSwitch(page) => {
                self.page = page;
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
            }
            Action::PanelSwitch(tab) => {
                self.panel_tab = tab;
                self.dirty = true;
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
            }
            Action::HistorySelect(index) => {
                self.history_selected = index;
                self.clamp_history();
                self.dirty = true;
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
            }
            Action::HistoryCopy => {
                self.clamp_history();
                let sql = self
                    .history_filtered()
                    .get(self.history_selected)
                    .map(|entry| entry.sql.clone());
                match sql {
                    Some(sql) => {
                        self.pending_clipboard = Some(sql);
                        self.status_message = "copied SQL".into();
                    }
                    None => self.status_message = "no history entry".into(),
                }
                self.dirty = true;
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
            }
            Action::HistoryFilterStart => {
                self.history_filtering = true;
                self.history_query.clear();
                self.history_selected = 0;
                self.history_top = 0;
                self.dirty = true;
            }
            Action::HistoryFilterChar(ch) => {
                if self.history_filtering {
                    self.history_query.push(ch);
                    self.history_selected = 0;
                    self.history_top = 0;
                    self.dirty = true;
                }
            }
            Action::HistoryFilterBackspace => {
                if self.history_filtering {
                    self.history_query.pop();
                    self.history_selected = 0;
                    self.history_top = 0;
                    self.dirty = true;
                }
            }
            Action::HistoryFilterSubmit => {
                self.history_filtering = false;
                self.dirty = true;
            }
            Action::HistoryFilterCancel => {
                self.history_filtering = false;
                self.history_query.clear();
                self.history_selected = 0;
                self.history_top = 0;
                self.dirty = true;
            }
            Action::SettingsMove(down) => {
                let count = pgx_ui::pages::SETTING_COUNT;
                self.settings_selected = if down {
                    (self.settings_selected + 1).min(count - 1)
                } else {
                    self.settings_selected.saturating_sub(1)
                };
                self.dirty = true;
            }
            Action::SettingsSelect(index) => {
                self.settings_selected = index.min(pgx_ui::pages::SETTING_COUNT - 1);
                self.dirty = true;
            }
            Action::SettingsToggle => {
                self.toggle_settings_row();
                self.dirty = true;
            }
            Action::SettingsAdjust(delta) => {
                match self.settings_selected {
                    1 => {
                        self.layout.tree_width =
                            (self.layout.tree_width + delta as f32 * 0.02).clamp(0.12, 0.45);
                        self.status_message = format!(
                            "sidebar width: {}%",
                            (self.layout.tree_width * 100.0) as u16
                        );
                    }
                    2 => {
                        self.layout.editor_width =
                            (self.layout.editor_width + delta as f32 * 0.05).clamp(0.25, 0.75);
                        self.status_message = format!(
                            "editor width: {}%",
                            (self.layout.editor_width * 100.0) as u16
                        );
                    }
                    _ => self.toggle_settings_row(),
                }
                self.dirty = true;
            }
            Action::ConnMove(down) => {
                if self.conn_form.is_none() {
                    self.clamp_conn();
                    let len = self.connections.len();
                    if len > 0 {
                        self.conn_selected = if down {
                            (self.conn_selected + 1).min(len - 1)
                        } else {
                            self.conn_selected.saturating_sub(1)
                        };
                    }
                    self.conn_confirm_delete = false;
                }
                self.dirty = true;
            }
            Action::ConnSelect(index) => {
                if self.conn_form.is_none() {
                    self.conn_selected = index;
                    self.clamp_conn();
                    self.conn_confirm_delete = false;
                }
                self.dirty = true;
            }
            Action::ConnConnect => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected) {
                    self.pending_connect_saved = Some(entry.clone());
                    self.status_message = format!("connecting {}", entry.name);
                } else {
                    self.status_message = "no saved connection — n to create".into();
                }
                self.dirty = true;
            }
            Action::ConnNew => {
                self.conn_form = Some(ConnectionForm::blank());
                self.conn_confirm_delete = false;
                self.focus = Pane::Results;
                self.dirty = true;
            }
            Action::ConnEdit => {
                self.clamp_conn();
                match self.connections.entries().get(self.conn_selected) {
                    Some(entry) => {
                        self.conn_form = Some(ConnectionForm::from_saved(entry));
                        self.focus = Pane::Results;
                    }
                    None => {
                        self.status_message = "no saved connection — n to create".into();
                    }
                }
                self.dirty = true;
            }
            Action::ConnDelete => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected) {
                    if self.conn_confirm_delete {
                        let name = entry.name.clone();
                        self.connections.remove(&name);
                        match self.persist_connections() {
                            Ok(()) => self.status_message = format!("deleted {name}"),
                            Err(error) => {
                                self.status_message =
                                    format!("delete saved but write failed: {error}")
                            }
                        }
                        self.conn_confirm_delete = false;
                        self.clamp_conn();
                    } else {
                        self.conn_confirm_delete = true;
                        self.status_message = format!("press d again to delete {}", entry.name);
                    }
                }
                self.dirty = true;
            }
            Action::ConnFormMove(down) => {
                if let Some(form) = self.conn_form.as_mut() {
                    form.typing = false;
                    form.move_field(down);
                }
                self.dirty = true;
            }
            Action::ConnFormSelect(index) => {
                if let Some(form) = self.conn_form.as_mut() {
                    form.selected = index.min(CONN_SAVE_ROW);
                    form.typing = false;
                }
                self.dirty = true;
            }
            Action::ConnFormStartTyping => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.selected < CONN_SAVE_ROW
                {
                    form.typing = true;
                }
                self.dirty = true;
            }
            Action::ConnFormStopTyping => {
                if let Some(form) = self.conn_form.as_mut() {
                    form.typing = false;
                    if form.selected == CONN_URL && !form.values[CONN_URL].trim().is_empty() {
                        match form.apply_url() {
                            Ok(()) => {
                                form.selected = CONN_NAME;
                                self.status_message =
                                    "filled fields from url — review and save".into();
                            }
                            Err(message) => self.status_message = message,
                        }
                    }
                }
                self.dirty = true;
            }
            Action::ConnFormChar(ch) => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.typing
                    && form.selected < CONN_SAVE_ROW
                {
                    form.values[form.selected].push(ch);
                }
                self.dirty = true;
            }
            Action::ConnFormText(text) => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.typing
                    && form.selected < CONN_SAVE_ROW
                {
                    let clean: String =
                        text.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
                    form.values[form.selected].push_str(clean.trim());
                }
                self.dirty = true;
            }
            Action::ConnFormBackspace => {
                if let Some(form) = self.conn_form.as_mut()
                    && form.typing
                    && form.selected < CONN_SAVE_ROW
                {
                    form.values[form.selected].pop();
                }
                self.dirty = true;
            }
            Action::ConnFormCancel => {
                if self.conn_form.take().is_some() {
                    self.status_message = "cancelled".into();
                    self.focus = Pane::Tree;
                }
                self.dirty = true;
            }
            Action::ConnFormSave => {
                if let Some(form) = self.conn_form.clone() {
                    match form.to_saved() {
                        Ok(entry) => {
                            if let Some(old) = &form.editing
                                && old != &entry.name
                            {
                                self.connections.remove(old);
                            }
                            self.connections.upsert(entry.clone());
                            match self.persist_connections() {
                                Ok(()) => {
                                    self.conn_form = None;
                                    if let Some(index) = self
                                        .connections
                                        .entries()
                                        .iter()
                                        .position(|e| e.name == entry.name)
                                    {
                                        self.conn_selected = index;
                                    }
                                    self.focus = Pane::Tree;
                                    self.status_message = format!("saved {} (0600)", entry.name);
                                }
                                Err(error) => {
                                    self.status_message =
                                        format!("save failed: {error} — form kept, Esc to cancel");
                                }
                            }
                        }
                        Err(message) => self.status_message = message,
                    }
                }
                self.dirty = true;
            }
            Action::ReplaceBuffer(text) => {
                self.editor = EditorState::new(&text);
                self.sync_active_tab();
                self.completion.close();
                self.status_message = "buffer edited".into();
                self.dirty = true;
            }
            Action::SpacePrefix => {
                self.space_prefix = !self.space_prefix;
                self.dirty = true;
            }
            Action::Run(whole) => {
                let confirm = self.pending_confirm.is_some();
                self.start_run(whole, confirm);
            }
            Action::RunConfirmed => self.start_run(false, true),
            Action::HelpOpen => {
                self.help_open = true;
                self.help_scroll = 0;
                self.help_filter.clear();
                self.help_searching = false;
                self.dirty = true;
            }
            Action::HelpClose => {
                self.help_open = false;
                self.help_scroll = 0;
                self.help_filter.clear();
                self.help_searching = false;
                self.dirty = true;
            }
            Action::HelpSearchStart => {
                if self.help_open {
                    self.help_searching = true;
                    self.dirty = true;
                }
            }
            Action::HelpSearchChar(ch) => {
                if self.help_open && self.help_searching {
                    self.help_filter.push(ch);
                    self.help_scroll = 0;
                    self.clamp_help();
                    self.dirty = true;
                }
            }
            Action::HelpSearchBackspace => {
                if self.help_open && self.help_searching {
                    self.help_filter.pop();
                    self.help_scroll = 0;
                    self.clamp_help();
                    self.dirty = true;
                }
            }
            Action::HelpSearchSubmit => {
                if self.help_open {
                    self.help_searching = false;
                    self.clamp_help();
                    self.dirty = true;
                }
            }
            Action::HelpSearchCancel => {
                if self.help_open {
                    self.help_searching = false;
                    self.help_filter.clear();
                    self.help_scroll = 0;
                    self.clamp_help();
                    self.dirty = true;
                }
            }
            Action::HelpScroll(delta) => {
                if self.help_open {
                    if delta >= 0 {
                        self.help_scroll = self.help_scroll.saturating_add(delta as usize);
                    } else {
                        self.help_scroll = self.help_scroll.saturating_sub(delta.unsigned_abs());
                    }
                    self.clamp_help();
                    self.dirty = true;
                }
            }
            Action::HelpGoto(end) => {
                if self.help_open {
                    self.help_scroll = if end { usize::MAX } else { 0 };
                    self.clamp_help();
                    self.dirty = true;
                }
            }
            Action::CancelQuery => {
                if self.running {
                    self.cancel_flag.store(true, Ordering::SeqCst);
                    self.status_message = "cancelling".into();
                    self.dirty = true;
                } else {
                    self.request_quit();
                }
            }
            Action::Reconnect => {
                self.connection_lost = false;
                self.status_message = "reconnecting".into();
                self.dirty = true;
            }
            Action::DbEvent(event) => self.apply_db_event(event),
            Action::EditorKey(key) => {
                // Search prompt owns keys before Insert/completion handling.
                if self.editor_searching {
                    self.editor_key(key);
                    self.dirty = true;
                    return;
                }
                // While the completion popup is open, navigation and accept
                // keys are consumed by it; everything else closes it first.
                if self.completion.open {
                    match key {
                        Key::Down => {
                            self.completion.move_selection(true);
                            self.dirty = true;
                            return;
                        }
                        Key::Up => {
                            self.completion.move_selection(false);
                            self.dirty = true;
                            return;
                        }
                        Key::Tab | Key::Enter => {
                            if let Some(label) = self.completion.selected_label().map(str::to_owned)
                            {
                                self.accept_completion(&label);
                            }
                            self.completion.close();
                            self.dirty = true;
                            return;
                        }
                        Key::Esc => {
                            self.completion.close();
                            // In Insert mode the same Esc also leaves Insert;
                            // only Normal mode consumes it to close the popup.
                            if self.editor.mode != EditorMode::Insert {
                                self.dirty = true;
                                return;
                            }
                        }
                        _ => self.completion.close(),
                    }
                }
                if matches!(key, Key::Ctrl('x')) && self.editor.mode == EditorMode::Insert {
                    self.refresh_completion();
                    self.dirty = true;
                    return;
                }
                self.editor_key(key);
                // Typing in Insert mode opens the popup (or re-ranks it)
                // once there is an identifier prefix or a trailing dot.
                if self.editor.mode == EditorMode::Insert {
                    let typing = match key {
                        Key::Char(ch) => {
                            ch.is_alphanumeric() || ch == '_' || ch == '"' || ch == '.'
                        }
                        Key::Backspace => true,
                        _ => false,
                    };
                    if typing {
                        let head = self.editor.selection.head();
                        let before = self.editor.buffer.slice(0, head);
                        let has_prefix = !trailing_prefix(&before).is_empty();
                        let qualified =
                            matches!(context::classify(&before), Context::SchemaQualified(_));
                        if has_prefix || qualified {
                            self.refresh_completion();
                        } else if self.completion.open {
                            self.completion.close();
                        }
                    }
                }
                self.dirty = true;
            }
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
                // Paste and external edits must not leave a stale popup open.
                self.completion.close();
                command::apply(&mut self.editor, command);
                self.dirty = true;
            }
            Action::Redraw => {
                self.clamp_help();
                self.clamp_grid();
                self.clamp_tree();
                self.clamp_history();
                self.clamp_pager();
                self.dirty = true;
            }
            Action::Tick => self.dirty = true,
            Action::ForcePanic => self.dirty = true,
            Action::Quit => self.request_quit(),
        }
        if follow_cursor {
            self.follow_editor();
        }
    }

    /// Drop one-shot input state when focus/page/mouse context changes.
    fn clear_transient(&mut self) {
        self.pane_prefix = false;
        self.space_prefix = false;
        self.grid_prefix = false;
        self.tree_prefix = false;
        self.key_prefix.clear();
        self.await_char = None;
        self.editor_searching = false;
        self.grid_searching = false;
        self.tree_filtering = false;
        self.history_filtering = false;
        if let Some(form) = self.conn_form.as_mut() {
            form.typing = false;
        }
        self.completion.close();
    }

    /// Quit, unless a transaction is still open: warn once and require a
    /// second quit request so an uncommitted transaction is not lost by
    /// accident.
    fn request_quit(&mut self) {
        if self.txn == "idle" || self.quit_pending {
            self.quit = true;
        } else {
            self.quit_pending = true;
            self.status_message =
                format!("open transaction ({}) — press q again to quit", self.txn);
        }
        self.dirty = true;
    }

    /// Compute layout rects from the last known terminal size, if known.
    fn layout_rects(&self) -> Option<pgx_ui::layout::LayoutRects> {
        let (cols, rows) = self.term_size;
        if cols == 0 || rows == 0 {
            return None;
        }
        Some(pgx_ui::layout::compute(
            ratatui::layout::Rect::new(0, 0, cols, rows),
            &self.layout,
        ))
    }

    fn schema_area(&self) -> Option<ratatui::layout::Rect> {
        self.layout_rects()
            .map(|rects| pgx_ui::layout::content_area(&rects))
    }

    fn clamp_schema_view(&mut self) {
        if let Some(area) = self.schema_area() {
            pgx_ui::schema_map::clamp_view(&mut self.schema_map, &self.schema_graph, area);
        }
    }

    fn focus_schema_view(&mut self) {
        if let Some(area) = self.schema_area() {
            pgx_ui::schema_map::focus_selected(&mut self.schema_map, &self.schema_graph, area);
        }
    }

    /// Rows visible in the results body (header and truncated notice excluded).
    fn results_visible_rows(&self) -> usize {
        let Some(rects) = self.layout_rects() else {
            return 18;
        };
        let border = if self.grid.border == 0 { 0 } else { 2 };
        let inner = rects.results.height.saturating_sub(border);
        let notice = u16::from(self.first_set().is_some_and(|set| set.truncated));
        inner.saturating_sub(1 + notice).max(1) as usize
    }

    /// `GridState::clamp` expects a rect height (it subtracts a 2-row frame).
    fn grid_clamp_height(&self) -> usize {
        self.results_visible_rows().saturating_add(2)
    }

    fn tree_height(&self) -> usize {
        self.layout_rects()
            .map_or(20, |rects| rects.tree.height as usize)
    }

    fn history_visible_rows(&self) -> usize {
        self.layout_rects().map_or(20, |rects| {
            rects.tree.height.saturating_sub(2).max(1) as usize
        })
    }

    fn pager_visible_rows(&self) -> usize {
        let (_, rows) = self.term_size;
        if rows == 0 {
            20
        } else {
            rows.saturating_sub(2).max(1) as usize
        }
    }

    /// `PagerState::scroll/goto` reserve one extra line in their max-top math.
    fn pager_window_param(&self) -> usize {
        self.pager_visible_rows().saturating_add(1)
    }

    fn clamp_tree(&mut self) {
        let height = self.tree_height();
        self.tree.clamp(height);
    }

    fn clamp_help(&mut self) {
        let rows = pgx_ui::help::rows(&self.keymap);
        let total = pgx_ui::help::filter_rows(&rows, &self.help_filter).len();
        let visible = self.help_visible_rows();
        self.help_scroll = self.help_scroll.min(total.saturating_sub(visible));
    }

    fn help_visible_rows(&self) -> usize {
        let (_, rows) = self.term_size;
        if rows == 0 {
            20
        } else {
            rows.saturating_sub(2).max(1) as usize
        }
    }

    fn clamp_pager(&mut self) {
        if !self.pager.open {
            return;
        }
        let total = self.pager.line_count();
        let visible = self.pager_visible_rows();
        let max_top = total.saturating_sub(visible);
        self.pager.top = self.pager.top.min(max_top);
        self.pager.cursor = self.pager.cursor.min(total);
    }

    /// Keep the editor cursor inside the visible area: vertical scroll and
    /// horizontal offset follow the cursor, using the last known terminal size.
    fn follow_editor(&mut self) {
        let (cols, rows) = self.term_size;
        if cols == 0 || rows == 0 {
            return;
        }
        let rects =
            pgx_ui::layout::compute(ratatui::layout::Rect::new(0, 0, cols, rows), &self.layout);
        let inner_h = usize::from(rects.editor.height.saturating_sub(2)).max(1);
        let inner_w = usize::from(rects.editor.width.saturating_sub(2)).max(1);
        let gutter = pgx_ui::editor::gutter_width(self.editor.buffer.line_count());
        let text_w = inner_w.saturating_sub(gutter).max(1);
        let head = self.editor.selection.head();
        let line = self.editor.buffer.line_of(head);
        let col = self.editor.buffer.visual_column(head);

        let mut scroll = self.editor.scroll;
        if line < scroll {
            scroll = line;
        }
        if line >= scroll + inner_h {
            scroll = line + 1 - inner_h;
        }
        let max_scroll = self.editor.buffer.line_count().saturating_sub(inner_h);
        self.editor.scroll = scroll.min(max_scroll);

        let mut left = self.editor.left_col;
        if col < left {
            left = col;
        }
        if col + 1 > left + text_w {
            left = col + 1 - text_w;
        }
        // Clamp back toward column zero when the terminal grows or the line
        // is short, so text does not stay hidden after a narrow resize.
        let content_w = self
            .editor
            .buffer
            .line_visual_width(line)
            .max(col + 1)
            .saturating_sub(text_w);
        self.editor.left_col = left.min(content_w);
    }

    /// Active result set (the one the grid is showing).
    pub fn active_set(&self) -> Option<&ResultSet> {
        self.first_set()
    }

    fn first_set(&self) -> Option<&ResultSet> {
        self.results
            .get(self.result_index)
            .or_else(|| self.results.first())
    }

    /// History entries for the History page: newest first, filtered to the
    /// active connection unless "all connections" scope is on (or no DB is
    /// connected), then by `history_query` over SQL + connection.
    pub fn history_filtered(&self) -> Vec<&HistoryEntry> {
        let scoped = !self.history_scope_all && self.connected;
        let needle = self.history_query.to_lowercase();
        self.history
            .entries()
            .iter()
            .rev()
            .filter(|entry| !scoped || entry.connection == self.connection_label)
            .filter(|entry| {
                needle.is_empty()
                    || entry.sql.to_lowercase().contains(&needle)
                    || entry.connection.to_lowercase().contains(&needle)
            })
            .collect()
    }

    fn clamp_conn(&mut self) {
        let len = self.connections.len();
        self.conn_selected = if len == 0 {
            0
        } else {
            self.conn_selected.min(len - 1)
        };
    }

    fn persist_connections(&self) -> std::io::Result<()> {
        match &self.connections_path {
            Some(path) => self.connections.save(path),
            None => Err(std::io::Error::other("no connections path")),
        }
    }

    fn clamp_history(&mut self) {
        let len = self.history_filtered().len();
        if len == 0 {
            self.history_selected = 0;
            self.history_top = 0;
            return;
        }
        self.history_selected = self.history_selected.min(len - 1);
        let visible = self.history_visible_rows();
        if self.history_selected < self.history_top {
            self.history_top = self.history_selected;
        }
        if self.history_selected >= self.history_top + visible {
            self.history_top = self.history_selected - visible + 1;
        }
        self.history_top = self.history_top.min(len.saturating_sub(visible));
    }

    /// Enter/h on a settings row: cycle theme or flip a boolean.
    fn toggle_settings_row(&mut self) {
        match self.settings_selected {
            0 => {
                const THEMES: [&str; 6] = [
                    "vscode",
                    "petrol",
                    "terminal",
                    "nord",
                    "tokyo",
                    "catppuccin",
                ];
                let index = THEMES
                    .iter()
                    .position(|name| *name == self.theme_name.as_str())
                    .unwrap_or(0);
                let name = THEMES[(index + 1) % THEMES.len()];
                self.theme = pgx_ui::theme::Theme::builtin(name);
                self.theme_name = name.into();
                self.status_message = format!("theme: {name}");
            }
            3 => {
                self.read_only = !self.read_only;
                self.pending_read_only = Some(self.read_only);
                self.status_message =
                    format!("read-only: {}", if self.read_only { "on" } else { "off" });
            }
            4 => {
                self.confirm_dangerous = !self.confirm_dangerous;
                self.status_message = format!(
                    "confirm dangerous: {}",
                    if self.confirm_dangerous { "on" } else { "off" }
                );
            }
            5 => {
                self.grid.zebra = !self.grid.zebra;
                self.status_message = format!(
                    "zebra stripes: {}",
                    if self.grid.zebra { "on" } else { "off" }
                );
            }
            _ => {
                self.status_message = "h/l to adjust".into();
            }
        }
    }

    /// Plain-text rendering of the current results for the pager.
    fn results_text(&self) -> String {
        let mut out = String::new();
        for (index, set) in self.results.iter().enumerate() {
            if self.results.len() > 1 {
                out.push_str(&format!("-- result {}/{}\n", index + 1, self.results.len()));
            }
            if !set.columns.is_empty() {
                out.push_str(&set.columns.join(" | "));
                out.push('\n');
            }
            for row in &set.rows {
                out.push_str(
                    &row.iter()
                        .map(|cell| cell.clone().unwrap_or_else(|| "NULL".into()))
                        .collect::<Vec<_>>()
                        .join(" | "),
                );
                out.push('\n');
            }
            out.push('\n');
        }
        out
    }

    /// Insert text at the cursor, replacing any selection.
    fn insert_text(&mut self, text: &str) {
        command::apply(&mut self.editor, Command::InsertText(text.to_owned()));
    }

    /// Save the live editor into the active tab.
    fn sync_active_tab(&mut self) {
        let text = self.editor.buffer.text();
        let cursor = self.editor.selection.head();
        self.tabs.sync_active(&text, cursor);
    }

    /// Record the last run into history (masked) and append to disk.
    fn record_history(&mut self, elapsed: std::time::Duration, success: bool) {
        let Some(request) = self.pending_history.take() else {
            return;
        };
        let sql = mask_secrets(&request.sql);
        let entry = HistoryEntry {
            sql,
            connection: self.connection_label.clone(),
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            duration_ms: elapsed.as_millis() as u64,
            success,
        };
        self.history.record(entry.clone());
        if let Some(path) = &self.history_path {
            History::append(path, &entry);
        }
    }

    /// Load the active tab's text and cursor into the editor.
    fn load_active_tab(&mut self) {
        if let Some(tab) = self.tabs.active_tab() {
            let text = tab.text.clone();
            let cursor = tab.cursor;
            self.editor = EditorState::new(&text);
            let cursor = cursor.min(self.editor.buffer.len_chars());
            self.editor
                .set_selection(pgx_edit::selection::Selection::point(cursor));
        }
    }

    /// Rebuild completion candidates from the catalog snapshot and the
    /// statement before the cursor. Runs in the reducer but is pure memory
    /// work over the cache; catalog refresh happens in background tasks.
    fn refresh_completion(&mut self) {
        let head = self.editor.selection.head();
        let before = self.editor.buffer.slice(0, head);
        let prefix = trailing_prefix(&before);
        let context = context::classify(&before);

        let mut candidates: Vec<pgx_ui::completion::Candidate> = Vec::new();
        match context {
            Context::SchemaQualified(base) => {
                // `base.`: columns when base is a statement alias, otherwise
                // tables/views of that schema.
                let aliases = context::aliases(&before);
                if let Some((_, relation)) = aliases.iter().find(|(alias, _)| *alias == base) {
                    candidates.extend(
                        self.catalog
                            .columns_of(&normalize_relation(relation))
                            .into_iter()
                            .map(to_candidate),
                    );
                } else {
                    candidates.extend(
                        self.catalog
                            .schema_items(&base)
                            .into_iter()
                            .map(to_candidate),
                    );
                }
            }
            Context::Relation => {
                candidates.extend(
                    self.catalog
                        .items()
                        .iter()
                        .filter(|item| {
                            matches!(
                                item.kind,
                                CompletionKind::Table
                                    | CompletionKind::View
                                    | CompletionKind::MatView
                            )
                        })
                        .map(|item| to_candidate(item.clone())),
                );
            }
            Context::General => {
                candidates.extend(keyword_items().into_iter().map(to_candidate));
                candidates.extend(
                    self.catalog
                        .items()
                        .iter()
                        .map(|item| to_candidate(item.clone())),
                );
            }
        }

        self.completion.candidates = candidates;
        self.completion.rank(&prefix);
        self.completion.prefix = prefix;
        self.completion.open = !self.completion.candidates.is_empty();
    }

    /// Insert the accepted label, replacing the trailing prefix word.
    fn accept_completion(&mut self, label: &str) {
        let head = self.editor.selection.head();
        let before = self.editor.buffer.slice(0, head);
        let prefix_len = trailing_prefix(&before).chars().count();
        let start = head.saturating_sub(prefix_len);
        if prefix_len > 0 {
            self.editor.buffer.remove(start, head);
            self.editor
                .set_selection(pgx_edit::selection::Selection::point(start));
        }
        command::apply(&mut self.editor, Command::InsertText(label.to_owned()));
    }

    /// One-line hotkey hints for the active mode, overlay, pane, or page.
    /// Rendered in the footer above the status bar.
    pub fn context_hints(&self) -> &'static str {
        if self.mode == Mode::Command {
            return "Enter submit · Esc cancel · Backspace edit";
        }
        if self.grid_searching {
            return "type to search · Enter jump · Esc cancel";
        }
        if self.tree_filtering || self.history_filtering {
            return "type to filter · Enter apply · Esc cancel";
        }
        if self.context.open {
            return "j/k move · Enter select · Esc close";
        }
        if self.picker.open {
            return "type to filter · Up/Down move · Enter/Tab accept · Esc cancel";
        }
        if self.space_prefix {
            return "r run · R all · t tree · d map · h history · c connections · s snippets · ? help";
        }
        if self.pane_prefix {
            return "choose pane: h tree · j results · k/l editor";
        }
        match self.page {
            Page::History => "j/k move · Enter open · y copy · a scope · / filter · Esc back",
            Page::Connections => {
                if let Some(form) = &self.conn_form {
                    if form.typing {
                        "type value · Enter done · Esc finish"
                    } else {
                        "j/k field · i/Enter edit/save · Esc cancel"
                    }
                } else {
                    "j/k move · Enter connect · n new · e edit · d delete · r reconnect"
                }
            }
            Page::Settings => "j/k move · h/l adjust · Enter toggle · Esc back",
            Page::Schema => {
                if self.schema_map.filtering {
                    "type to filter · Enter apply · Esc cancel"
                } else {
                    "Tab select · hjkl pan · f fit · +/- zoom · 0 reset · / filter · Enter query · r refresh · Esc back"
                }
            }
            Page::Sql => match self.focus {
                Pane::Tree => {
                    "j/k move · l/h expand · Enter detail · / filter · s select · r refresh"
                }
                Pane::Results => {
                    if self.grid.inspecting {
                        "Esc close inspector"
                    } else {
                        "hjkl move · Enter inspect · s sort · x expand · f freeze · y/Y copy · / search · [ ] switch"
                    }
                }
                Pane::Editor => {
                    if self.editor.mode == EditorMode::Insert {
                        "Esc normal · Tab/Ctrl-x complete · Enter newline"
                    } else {
                        "i insert · Alt-Enter run · Space menu · : command · / search · ? help · Ctrl-w pane"
                    }
                }
            },
        }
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
        if self.grid.detail_mode {
            self.grid.ensure_widths(columns);
            self.grid.row = self.grid.row.min(rows.saturating_sub(1));
            self.grid.col = self.grid.col.min(columns.saturating_sub(1));
            self.grid.top = self.grid.row;
            return;
        }
        self.grid.clamp(rows, columns, self.grid_clamp_height());
    }

    /// Guard-check a run: dangerous SQL prompts first (R10).
    fn start_run(&mut self, whole: bool, confirmed: bool) {
        if !self.connected {
            self.status_message = "not connected — :connect <url>".into();
            self.dirty = true;
            return;
        }
        if self.running {
            self.status_message = "query already running — Ctrl-c cancels".into();
            self.dirty = true;
            return;
        }
        let request = self.run_request(whole);
        // A confirmation only applies to the exact same statement that was
        // prompted. If the buffer changed in between, evaluate the new SQL.
        let pending_confirmed = confirmed
            && self
                .pending_confirm
                .as_ref()
                .is_some_and(|pending| pending.sql == request.sql);
        self.pending_confirm = None;
        if self.read_only && crate::guard::is_write(&request.sql) {
            self.status_message = "read-only: write rejected".into();
            self.dirty = true;
            return;
        }
        if !self.read_only
            && self.confirm_dangerous
            && !pending_confirmed
            && crate::guard::classify(&request.sql).is_some()
        {
            self.pending_confirm = Some(request);
            self.status_message = "dangerous statement — run again to confirm".into();
            self.dirty = true;
            return;
        }
        self.pending_history = Some(request.clone());
        self.pending_run = Some(request);
        self.running = true;
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.status_message = "running".into();
        self.dirty = true;
    }

    /// Execute a `:` command line. Unknown commands report instead of
    /// silently doing nothing.
    fn submit_command(&mut self, command: &str) {
        if command.is_empty() {
            return;
        }
        let mut parts = command.split_whitespace();
        let verb = parts.next().unwrap_or("");
        match verb {
            "q" | "quit" => self.request_quit(),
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
                let format = parts
                    .next()
                    .and_then(pgx_db::export::Format::parse)
                    .unwrap_or(pgx_db::export::Format::Csv);
                let path = parts
                    .next()
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("export.{}", format.extension()));
                self.reduce(Action::ExportTo(format, path));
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
                let name = parts.next().unwrap_or("").to_owned();
                if name.is_empty() {
                    self.status_message = format!(
                        "theme: {} (built-in: vscode, petrol, terminal)",
                        self.theme_name
                    );
                } else {
                    self.reduce(Action::SetTheme(name));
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
                    }
                    ("read-only" | "readonly", "off" | "false" | "0") => {
                        self.read_only = false;
                        self.pending_read_only = Some(false);
                        self.status_message = "read-only: off".into();
                    }
                    ("expand" | "expanded", "on" | "true" | "1") => {
                        self.grid.expanded = true;
                        self.status_message = "expanded: on".into();
                    }
                    ("expand" | "expanded", "off" | "false" | "0") => {
                        self.grid.expanded = false;
                        self.status_message = "expanded: off".into();
                    }
                    ("wrap", value) if !value.is_empty() => {
                        self.pager.wrap = matches!(value, "on" | "true" | "1");
                        self.status_message = format!("wrap: {value}");
                    }
                    ("confirm-dangerous" | "confirm_dangerous", "on" | "true" | "1") => {
                        self.confirm_dangerous = true;
                        self.status_message = "confirm dangerous: on".into();
                    }
                    ("confirm-dangerous" | "confirm_dangerous", "off" | "false" | "0") => {
                        self.confirm_dangerous = false;
                        self.status_message = "confirm dangerous: off".into();
                    }
                    ("", _) => self.status_message = "usage: :set <key> <value>".into(),
                    (key, "") => self.status_message = format!("usage: :set {key} <value>"),
                    (key, value) => {
                        self.status_message = format!("unknown setting: {key} {value}");
                    }
                }
            }
            "help" => self.help_open = true,
            "schema" | "map" | "graph" => self.reduce(Action::SchemaMapOpen),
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
                _ => self.reduce(Action::PageSwitch(Page::Connections)),
            },
            "conninfo" => self.reduce(Action::ConnInfo),
            other => self.status_message = format!("unknown command: {other}"),
        }
    }

    /// Write the active result set to `path` in `format`. Truncated CSV/TSV
    /// results are re-run through server-side `COPY` in the main loop so the
    /// file contains the full result rather than the capped rows.
    fn start_export(&mut self, format: pgx_db::export::Format, path: String) {
        let truncated = self.first_set().is_some_and(|set| set.truncated);
        let streamable = matches!(
            format,
            pgx_db::export::Format::Csv | pgx_db::export::Format::Tsv
        );
        if truncated
            && streamable
            && self.results.len() == 1
            && let Some(sql) = self.result_sql.clone()
            && splitter::split(&sql).len() == 1
        {
            self.pending_export = Some(ExportRequest {
                sql,
                path: path.clone(),
                format,
            });
            self.status_message = format!("exporting full result to {path}");
            self.dirty = true;
            return;
        }
        self.export_to(format, &path);
    }

    /// Write the first result set to `path` in `format`.
    fn export_to(&mut self, format: pgx_db::export::Format, path: &str) {
        let Some(set) = self.first_set() else {
            self.status_message = "nothing to export".into();
            self.dirty = true;
            return;
        };
        let path = std::path::PathBuf::from(path);
        match std::fs::File::create(&path) {
            Ok(mut file) => match pgx_db::export::write_set(&mut file, set, format) {
                Ok(()) => {
                    self.status_message =
                        format!("exported {} rows to {}", set.rows.len(), path.display());
                }
                Err(error) => self.status_message = format!("export failed: {error}"),
            },
            Err(error) => {
                self.status_message = format!("cannot create {}: {error}", path.display());
            }
        }
        self.dirty = true;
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
                let previous_label = self.connection_label.clone();
                let same_target = previous_label != "not connected" && previous_label == label;
                self.connected = true;
                self.connection_lost = false;
                self.connection_label = label;
                self.txn = "idle".into();
                self.status_message = "connected".into();
                self.running = false;
                self.cancel_flag = Arc::new(AtomicBool::new(false));
                self.pending_tree_refresh = true;
                self.pending_tree_detail = None;
                self.pending_tree_children = None;
                self.pending_graph_refresh = false;
                self.pending_listen = None;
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
                    self.grid.query.clear();
                    self.output_file = None;
                }
            }
            DbEvent::Results {
                sets,
                elapsed,
                txn,
                sql,
            } => {
                self.record_history(elapsed, true);
                self.results = sets;
                self.result_index = 0;
                self.grid.sort = None;
                self.grid.detail_mode = false;
                self.grid.row = 0;
                self.grid.col = 0;
                self.grid.top = 0;
                if let Some(sql) = sql {
                    self.last_sql = Some(sql.clone());
                    self.result_sql = Some(sql);
                } else {
                    self.result_sql = None;
                }
                if let Some(set) = self.results.first() {
                    self.grid.ensure_widths(set.columns.len());
                    self.clamp_grid();
                }
                self.error_caret = None;
                self.txn = txn_label(&txn);
                self.status_message = self.run_status(elapsed);
                self.running = false;
            }
            DbEvent::Error {
                message,
                position,
                buffer_start,
                txn,
            } => {
                self.record_history(std::time::Duration::ZERO, false);
                self.error_caret = position.map(|offset| buffer_start + offset);
                self.status_message = format!("query failed: {message}");
                self.txn = txn_label(&txn);
                self.running = false;
            }
            DbEvent::Cancelled => {
                self.status_message = "cancelled".into();
                self.running = false;
            }
            DbEvent::Disconnected => {
                self.connected = false;
                self.connection_lost = true;
                self.status_message = "connection lost — Enter to reconnect".into();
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
                for node in nodes {
                    self.tree_nodes.insert(node.id.clone(), node);
                }
                self.rebuild_tree_from_catalog();
                self.rebuild_completion_snapshot();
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
                self.result_sql = None;
                self.grid.sort = None;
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
                self.record_history(elapsed, error.is_none() && !cancelled);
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
                if !sets.is_empty() {
                    self.results = sets;
                    self.result_index = 0;
                    self.grid.sort = None;
                    self.grid.detail_mode = false;
                    self.grid.row = 0;
                    self.grid.col = 0;
                    self.grid.top = 0;
                    if !had_sql {
                        self.result_sql = None;
                    }
                    if let Some(set) = self.results.first() {
                        self.grid.ensure_widths(set.columns.len());
                        self.clamp_grid();
                    }
                }
                self.error_caret = None;
                self.txn = txn_label(&txn);
                self.running = false;
                self.status_message = if cancelled {
                    "cancelled".into()
                } else {
                    match error {
                        Some(message) => format!("query failed: {message}"),
                        None => self.run_status(elapsed),
                    }
                };
            }
            DbEvent::WatchUpdate { sets, elapsed, txn } => {
                self.results = sets;
                self.result_index = 0;
                self.result_sql = None;
                self.grid.detail_mode = false;
                if let Some(set) = self.results.first() {
                    self.grid.ensure_widths(set.columns.len());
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
            DbEvent::EditRequest { text } => {
                self.running = false;
                self.pending_edit = Some(text);
                self.status_message = "editing".into();
            }
            DbEvent::SetExpanded(value) => {
                self.grid.expanded = value.unwrap_or(!self.grid.expanded);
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
                self.toasts.show(&format!("{channel}: {payload}"), 15);
            }
        }
        self.dirty = true;
    }

    fn set_tree_roots(&mut self, nodes: Vec<CatalogNode>) {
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

    fn apply_tree_children(&mut self, parent_id: &str, nodes: Vec<CatalogNode>) {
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
    fn rebuild_tree_from_catalog(&mut self) {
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
    fn rebuild_completion_snapshot(&mut self) {
        let nodes: Vec<CatalogNode> = self.tree_nodes.values().cloned().collect();
        self.catalog = CatalogSnapshot::from_nodes(&nodes);
    }

    fn catalog_to_tree(node: &CatalogNode) -> TreeNode {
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

    fn editor_key(&mut self, key: Key) {
        // Editor search prompt (started by / in normal mode).
        if self.editor_searching {
            match key {
                Key::Char(ch) => {
                    self.editor_search.push(ch);
                    self.dirty = true;
                }
                Key::Backspace => {
                    self.editor_search.pop();
                    self.dirty = true;
                }
                Key::Enter => {
                    if self.editor.search(&self.editor_search, true) {
                        self.status_message = format!("found: {}", self.editor_search);
                    } else {
                        self.status_message = format!("not found: {}", self.editor_search);
                    }
                    self.editor_searching = false;
                    self.dirty = true;
                }
                Key::Esc => {
                    self.editor_searching = false;
                    self.editor_search.clear();
                    self.dirty = true;
                }
                _ => {}
            }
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

/// The word being completed at the end of `text`: identifier characters
/// after the last non-identifier character. A trailing `.` yields an empty
/// prefix (the qualified part is already in the text).
fn trailing_prefix(text: &str) -> String {
    text.chars()
        .rev()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_' || *ch == '"')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// `users` or `public.users` → `public.users` (best-effort: prepend the
/// first schema found in the snapshot, else keep as-is).
fn txn_label(raw: &str) -> String {
    match raw {
        "Idle" | "idle" => "idle".into(),
        "InTransaction" | "in transaction" => "in transaction".into(),
        "Failed" | "failed" => "failed".into(),
        other => other.to_owned(),
    }
}

fn normalize_relation(relation: &str) -> String {
    if relation.contains('.') {
        return relation.to_owned();
    }
    relation.to_owned()
}

fn to_candidate(item: pgx_db::completion::CompletionItem) -> pgx_ui::completion::Candidate {
    pgx_ui::completion::Candidate {
        label: item.label,
        detail: item.kind.suffix().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, AppState, Mode};
    use pgx_db::config::SslMode;
    use pgx_db::exec::DbEvent;
    use pgx_ui::layout::Pane;
    use pgx_ui::pages::{CONN_NAME, CONN_PASSWORD, CONN_PORT, CONN_SSL, CONN_URL, CONN_USER, Page};

    #[test]
    fn focus_switches_and_clears_prefix() {
        let mut state = AppState::default();
        state.reduce(Action::PanePrefix);
        state.reduce(Action::Focus(Pane::Tree));
        assert_eq!(state.focus, Pane::Tree);
        assert!(!state.pane_prefix);
    }

    #[test]
    fn focus_cycle_walks_panes_both_ways() {
        let mut state = AppState::default();
        state.reduce(Action::FocusCycle(false));
        assert_eq!(state.focus, Pane::Results);
        state.reduce(Action::FocusCycle(false));
        assert_eq!(state.focus, Pane::Tree);
        state.reduce(Action::FocusCycle(false));
        assert_eq!(state.focus, Pane::Editor);
        state.reduce(Action::FocusCycle(true));
        assert_eq!(state.focus, Pane::Tree);
    }

    #[test]
    fn context_hints_follow_mode_pane_and_page() {
        let mut state = AppState::default();
        assert!(state.context_hints().contains("Alt-Enter run"));
        state.editor.set_mode(pgx_edit::mode::Mode::Insert);
        assert!(state.context_hints().contains("complete"));
        state.editor.set_mode(pgx_edit::mode::Mode::Normal);
        state.reduce(Action::Focus(Pane::Results));
        assert!(state.context_hints().contains("inspect"));
        state.reduce(Action::Focus(Pane::Tree));
        assert!(state.context_hints().contains("detail"));
        state.reduce(Action::PageSwitch(Page::History));
        assert!(state.context_hints().contains("Enter open"));
        state.reduce(Action::PageSwitch(Page::Connections));
        assert!(state.context_hints().contains("Enter connect"));
        state.reduce(Action::ConnNew);
        assert!(state.context_hints().contains("edit"));
        state.reduce(Action::PageSwitch(Page::Settings));
        assert!(state.context_hints().contains("adjust"));
        state.reduce(Action::SetMode(Mode::Command));
        assert!(state.context_hints().contains("submit"));
    }

    #[test]
    fn menu_actions_report_when_they_cannot_run() {
        let mut state = AppState::default();
        state.reduce(Action::Run(false));
        assert!(
            state.status_message.contains("not connected"),
            "{}",
            state.status_message
        );
        state.reduce(Action::PagerOpen);
        assert_eq!(state.status_message, "nothing to page — run a query first");
        state.reduce(Action::GridToggleExpanded);
        assert!(
            state.status_message.contains("no results"),
            "{}",
            state.status_message
        );
        state.reduce(Action::TreeRefresh);
        assert!(
            state.status_message.contains("not connected"),
            "{}",
            state.status_message
        );
        state.reduce(Action::TabSwitch(4));
        assert!(
            state.status_message.contains("no tab 5"),
            "{}",
            state.status_message
        );
        state.reduce(Action::PickerOpenSnippets);
        assert!(
            state.status_message.contains("no snippets"),
            "{}",
            state.status_message
        );
    }

    #[test]
    fn page_switches_and_history_open_inserts_sql() {
        use pgx_db::history::HistoryEntry;
        let mut state = AppState::default();
        state.reduce(Action::PageSwitch(Page::History));
        assert_eq!(state.page, Page::History);
        state.history.record(HistoryEntry {
            sql: "select 42".into(),
            connection: "dev".into(),
            at: 1_700_000_000,
            duration_ms: 3,
            success: true,
        });
        state.reduce(Action::HistoryOpen);
        assert_eq!(state.page, Page::Sql);
        assert_eq!(state.focus, Pane::Editor);
        assert!(state.editor.buffer.text().contains("select 42"));
    }

    #[test]
    fn settings_toggle_and_adjust() {
        let mut state = AppState {
            settings_selected: 4,
            ..AppState::default()
        };
        state.reduce(Action::SettingsToggle);
        assert!(!state.confirm_dangerous);
        // Row 1: sidebar width adjusts and clamps.
        state.settings_selected = 1;
        state.reduce(Action::SettingsAdjust(1));
        assert!(state.layout.tree_width > 0.20);
        state.reduce(Action::SettingsAdjust(100));
        assert_eq!(state.layout.tree_width, 0.45);
        // Row 3: read-only flips.
        state.settings_selected = 3;
        state.reduce(Action::SettingsToggle);
        assert!(state.read_only);
        // Row 0: theme cycles through all built-ins and wraps.
        state.settings_selected = 0;
        state.theme_name = "vscode".into();
        state.reduce(Action::SettingsToggle);
        assert_eq!(state.theme_name, "petrol");
        state.reduce(Action::SettingsToggle);
        assert_eq!(state.theme_name, "terminal");
        assert_eq!(state.theme.background(), ratatui::style::Color::Reset);
        state.reduce(Action::SettingsToggle);
        assert_eq!(state.theme_name, "nord");
        state.reduce(Action::SettingsToggle);
        assert_eq!(state.theme_name, "tokyo");
        state.reduce(Action::SettingsToggle);
        assert_eq!(state.theme_name, "catppuccin");
        state.reduce(Action::SettingsToggle);
        assert_eq!(state.theme_name, "vscode");
        // Row 5: zebra stripes flip.
        state.settings_selected = 5;
        assert!(!state.grid.zebra);
        state.reduce(Action::SettingsToggle);
        assert!(state.grid.zebra);
        state.reduce(Action::SettingsToggle);
        assert!(!state.grid.zebra);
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
    fn command_unknown_reports_instead_of_silence() {
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "frobnicate".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert_eq!(state.status_message, "unknown command: frobnicate");
        assert!(!state.quit);
    }

    #[test]
    fn command_help_opens_help() {
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "help".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert!(state.help_open);
    }

    #[test]
    fn command_theme_switches_and_reports() {
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "theme petrol".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert_eq!(state.theme_name, "petrol");
        assert_eq!(
            state.theme.accent(),
            pgx_ui::theme::Theme::builtin("petrol").accent()
        );
        assert_eq!(state.status_message, "theme: petrol");
    }

    #[test]
    fn command_set_read_only_toggles() {
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "set read-only on".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert!(state.read_only);
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "set read-only off".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert!(!state.read_only);
    }

    #[test]
    fn cancel_query_sets_flag() {
        let mut state = AppState {
            running: true,
            ..AppState::default()
        };
        state.reduce(Action::CancelQuery);
        assert!(state.cancel_flag.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!state.pending_cancel);
        assert_eq!(state.status_message, "cancelling");
    }

    #[test]
    fn command_cancel_sets_pending_cancel() {
        let mut state = AppState {
            running: true,
            ..AppState::default()
        };
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "cancel".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert!(state.pending_cancel);
        assert_eq!(state.status_message, "cancelling");
    }

    #[test]
    fn command_run_requires_a_connection() {
        let mut state = AppState::default();
        state.reduce(Action::SetMode(Mode::Command));
        for ch in "run".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        // Disconnected: no query starts, but the verb is understood and says why.
        assert!(state.pending_run.is_none());
        assert_ne!(state.status_message, "unknown command: run");
    }

    #[test]
    fn context_menu_accept_copies_the_cell() {
        let mut state = AppState::default();
        state.reduce(Action::ContextOpen { x: 10, y: 5 });
        assert!(state.context.open);
        assert_eq!(state.context.selected_id(), Some("copy_cell"));
        state.reduce(Action::ContextMove(true));
        assert_eq!(state.context.selected_id(), Some("copy_row"));
        state.reduce(Action::ContextMove(false));
        state.reduce(Action::ContextAccept);
        assert!(!state.context.open);
    }

    #[test]
    fn context_menu_escape_closes_without_action() {
        let mut state = AppState::default();
        state.reduce(Action::ContextOpen { x: 1, y: 1 });
        state.reduce(Action::ContextClose);
        assert!(!state.context.open);
        assert!(state.context.items.is_empty());
    }

    #[test]
    fn connections_crud_and_connect() {
        let dir = std::env::temp_dir().join("pgx_conn_crud_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = AppState {
            connections_path: Some(dir.join("connections.toml")),
            ..AppState::default()
        };
        // Create from a pasted URL: n selects the url row, type, Enter fills.
        state.reduce(Action::ConnNew);
        state.reduce(Action::ConnFormStartTyping);
        for ch in "postgres://ada:secret@localhost:5432/app?sslmode=require".chars() {
            state.reduce(Action::ConnFormChar(ch));
        }
        state.reduce(Action::ConnFormStopTyping);
        let form = state.conn_form.as_ref().expect("form filled, not saved");
        assert_eq!(form.values[CONN_NAME], "app");
        assert_eq!(form.values[CONN_USER], "ada");
        assert_eq!(form.values[CONN_PASSWORD], "secret");
        assert_eq!(form.values[CONN_SSL], "require");
        assert_eq!(form.selected, CONN_NAME);
        state.reduce(Action::ConnFormSelect(usize::MAX)); // save row
        state.reduce(Action::ConnFormSave);
        assert!(state.conn_form.is_none(), "saved: {}", state.status_message);
        assert_eq!(state.connections.len(), 1);
        let saved = state.connections.get("app").unwrap();
        assert_eq!(saved.password.as_deref(), Some("secret"));
        assert_eq!(saved.sslmode, SslMode::Require);
        assert!(dir.join("connections.toml").exists());
        // Connect queues the saved entry.
        state.reduce(Action::ConnConnect);
        assert_eq!(
            state
                .pending_connect_saved
                .as_ref()
                .map(|e| e.name.as_str()),
            Some("app")
        );
        state.pending_connect_saved = None;
        // Delete needs the second press.
        state.reduce(Action::ConnDelete);
        assert_eq!(state.connections.len(), 1);
        state.reduce(Action::ConnDelete);
        assert_eq!(state.connections.len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conn_form_manual_fields_still_work() {
        let mut state = AppState::default();
        state.reduce(Action::ConnNew);
        state.reduce(Action::ConnFormSelect(CONN_NAME));
        state.reduce(Action::ConnFormStartTyping);
        for ch in "dev".chars() {
            state.reduce(Action::ConnFormChar(ch));
        }
        state.reduce(Action::ConnFormStopTyping);
        state.reduce(Action::ConnFormSelect(CONN_USER));
        state.reduce(Action::ConnFormStartTyping);
        for ch in "ada".chars() {
            state.reduce(Action::ConnFormChar(ch));
        }
        state.reduce(Action::ConnFormStopTyping);
        let entry = state.conn_form.as_ref().unwrap().to_saved().unwrap();
        assert_eq!(entry.name, "dev");
        assert_eq!(entry.user, "ada");
        assert_eq!(entry.host, "localhost");
        assert_eq!(entry.dbname, "ada");
    }

    #[test]
    fn conn_form_url_error_keeps_form_and_url_row() {
        let mut state = AppState::default();
        state.reduce(Action::ConnNew);
        state.reduce(Action::ConnFormStartTyping);
        for ch in "postgres://".chars() {
            state.reduce(Action::ConnFormChar(ch));
        }
        state.reduce(Action::ConnFormStopTyping);
        let form = state.conn_form.as_ref().unwrap();
        assert_eq!(form.selected, CONN_URL);
        assert_eq!(form.values[CONN_URL], "postgres://");
        assert!(
            state.status_message.contains("host"),
            "{}",
            state.status_message
        );
    }

    #[test]
    fn conn_form_rejects_bad_port() {
        let mut state = AppState::default();
        state.reduce(Action::ConnNew);
        state.reduce(Action::ConnFormSelect(CONN_PORT));
        state.reduce(Action::ConnFormStartTyping);
        for _ in 0..4 {
            state.reduce(Action::ConnFormBackspace);
        }
        for ch in "abc".chars() {
            state.reduce(Action::ConnFormChar(ch));
        }
        state.reduce(Action::ConnFormStopTyping);
        state.reduce(Action::ConnFormSelect(usize::MAX));
        state.reduce(Action::ConnFormSave);
        assert!(state.conn_form.is_some());
        assert!(
            state.status_message.contains("port"),
            "{}",
            state.status_message
        );
    }

    #[test]
    fn command_conn_add_connect_remove() {
        let dir = std::env::temp_dir().join("pgx_conn_cmd_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = AppState {
            connections_path: Some(dir.join("connections.toml")),
            ..AppState::default()
        };
        let run = |state: &mut AppState, cmd: &str| {
            state.reduce(Action::SetMode(Mode::Command));
            for ch in cmd.chars() {
                state.reduce(Action::CommandInsert(ch));
            }
            state.reduce(Action::CommandSubmit);
        };
        run(
            &mut state,
            "conn add prod postgres://bob@db.internal:5433/app",
        );
        assert_eq!(state.connections.get("prod").map(|e| e.port), Some(5433));
        // URL only: the name is derived from the database.
        run(&mut state, "conn add postgres://eve@db.internal/app2");
        assert_eq!(
            state.connections.get("app2").map(|e| e.user.as_str()),
            Some("eve")
        );
        run(&mut state, "conn connect prod");
        assert_eq!(
            state
                .pending_connect_saved
                .as_ref()
                .map(|e| e.name.as_str()),
            Some("prod")
        );
        run(&mut state, "conn remove prod");
        run(&mut state, "conn remove app2");
        assert!(state.connections.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn double_click_selects_word_under_cursor() {
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new("select count from t"),
            ..AppState::default()
        };
        state.reduce(Action::EditorSelectWord(8));
        assert_eq!(state.editor.selection.range(), (7, 12));
    }

    #[test]
    fn double_click_on_separator_keeps_cursor() {
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new("a b"),
            ..AppState::default()
        };
        let before = state.editor.selection;
        state.reduce(Action::EditorSelectWord(1));
        assert_eq!(state.editor.selection, before);
    }

    #[test]
    fn snippet_accept_inserts_the_body() {
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new(""),
            ..AppState::default()
        };
        let mut snippets = pgx_db::snippets::Snippets::default();
        snippets.snippets.insert(
            "count".into(),
            pgx_db::snippets::Snippet {
                body: "select count(*) from t".into(),
                description: "row count".into(),
            },
        );
        state.snippets = snippets;
        state.reduce(Action::PickerOpenSnippets);
        assert!(state.picker.open);
        state.reduce(Action::PickerAccept);
        assert!(!state.picker.open);
        assert_eq!(state.editor.buffer.text(), "select count(*) from t");
    }

    #[test]
    fn tree_expand_requests_children_and_shows_them() {
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        state.tree.set_roots(vec![pgx_ui::tree::TreeNode {
            id: "public".into(),
            label: "public".into(),
            leaf: false,
            expanded: false,
            children: Vec::new(),
        }]);
        state.tree.selected = "public".into();
        state.reduce(Action::TreeToggle);
        assert_eq!(state.pending_tree_children.as_deref(), Some("public"));
        let node = pgx_db::catalog::make_node(
            "public.users".into(),
            Some("public".into()),
            pgx_db::catalog::NodeKind::Table,
            "users".into(),
            true,
        );
        state.reduce(Action::DbEvent(DbEvent::CatalogChildren {
            parent_id: "public".into(),
            nodes: vec![node],
        }));
        let visible = state.tree.visible();
        assert!(visible.iter().any(|(id, _)| id == "public.users"));
    }

    #[test]
    fn catalog_loaded_lets_tree_filter_find_unexpanded_columns() {
        use pgx_db::catalog::{NodeKind, make_node};
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        let schema = make_node(
            "fixture".into(),
            None,
            NodeKind::Schema,
            "fixture".into(),
            true,
        );
        state.reduce(Action::DbEvent(DbEvent::CatalogSchemas(vec![
            schema.clone(),
        ])));
        let table = make_node(
            "fixture.users".into(),
            Some("fixture".into()),
            NodeKind::Table,
            "users".into(),
            true,
        );
        let email = make_node(
            "fixture.users.email".into(),
            Some("fixture.users".into()),
            NodeKind::Column,
            "email".into(),
            false,
        );
        state.reduce(Action::DbEvent(DbEvent::CatalogLoaded(vec![
            schema, table, email,
        ])));
        // Bulk-loaded schema already carries children: expanding needs no fetch.
        state.tree.selected = "fixture".into();
        state.reduce(Action::TreeToggle);
        assert!(state.pending_tree_children.is_none());
        assert!(
            state
                .tree
                .visible()
                .iter()
                .any(|(id, _)| id == "fixture.users")
        );
        // Filter reaches unexpanded columns while keeping ancestors.
        state.tree.filter = "email".into();
        let visible = state.tree.visible();
        assert!(visible.iter().any(|(id, _)| id == "fixture.users.email"));
        assert!(visible.iter().any(|(id, _)| id == "fixture.users"));
        assert!(visible.iter().any(|(id, _)| id == "fixture"));
        // Expanding a relation still fetches indexes/constraints/triggers.
        state.tree.filter.clear();
        state.tree.selected = "fixture.users".into();
        state.reduce(Action::TreeToggle);
        assert_eq!(
            state.pending_tree_children.as_deref(),
            Some("fixture.users")
        );
    }

    #[test]
    fn tree_insert_select_rejects_columns() {
        use pgx_db::catalog::{NodeKind, make_node};
        let mut state = AppState::default();
        let column = make_node(
            "public.users.email".into(),
            Some("public.users".into()),
            NodeKind::Column,
            "email".into(),
            false,
        );
        state.tree_nodes.insert(column.id.clone(), column);
        state.tree.selected = "public.users.email".into();
        state.editor = pgx_edit::editor::EditorState::new("select 1;");
        state.reduce(Action::TreeInsertSelect);
        assert_eq!(state.editor.buffer.text(), "select 1;");
        assert!(state.status_message.contains("table or view"));
    }

    #[test]
    fn tree_insert_select_adds_newlines() {
        let mut state = AppState::default();
        state.tree.selected = "public.users".into();
        state.editor = pgx_edit::editor::EditorState::new("select 1;");
        state.reduce(Action::TreeInsertSelect);
        assert_eq!(
            state.editor.buffer.text(),
            "select 1;\nSELECT * FROM \"public\".\"users\" LIMIT 100;\n"
        );
    }

    #[test]
    fn editor_scrolls_to_keep_cursor_visible() {
        let mut state = AppState {
            term_size: (60, 20),
            editor: pgx_edit::editor::EditorState::new(&"x".repeat(200)),
            ..AppState::default()
        };
        state.reduce(Action::Redraw);
        assert!(state.editor.left_col > 0, "long line should scroll left");
        assert!(state.editor.scroll == 0);

        let mut text = String::new();
        for i in 0..60 {
            text.push_str(&format!("select {i};\n"));
        }
        state.editor = pgx_edit::editor::EditorState::new(&text);
        state.reduce(Action::Redraw);
        assert!(state.editor.scroll > 0, "long buffer should scroll down");

        // Moving back to the top follows the cursor back.
        state
            .editor
            .set_selection(pgx_edit::selection::Selection::point(0));
        state.reduce(Action::Redraw);
        assert_eq!(state.editor.scroll, 0);
        assert_eq!(state.editor.left_col, 0);
    }

    #[test]
    fn dangerous_run_prompts_then_confirms() {
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        state.editor = pgx_edit::editor::EditorState::new("delete from t");
        state.reduce(Action::Run(false));
        assert!(state.pending_confirm.is_some());
        assert!(state.pending_run.is_none());
        state.reduce(Action::RunConfirmed);
        assert!(state.pending_confirm.is_none());
        assert!(state.pending_run.is_some());
    }

    #[test]
    fn repeated_run_confirms_pending_dangerous_statement() {
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        state.editor = pgx_edit::editor::EditorState::new("delete from t");
        state.reduce(Action::Run(false));
        assert!(state.pending_confirm.is_some());
        assert!(state.pending_run.is_none());
        state.reduce(Action::Run(false));
        assert!(state.pending_confirm.is_none());
        assert!(state.pending_run.is_some());

        // Editing to a different dangerous statement still re-prompts.
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        state.editor = pgx_edit::editor::EditorState::new("delete from t");
        state.reduce(Action::Run(false));
        state.editor = pgx_edit::editor::EditorState::new("drop table u");
        state.reduce(Action::Run(false));
        assert!(state.pending_confirm.is_some());
        assert!(state.pending_run.is_none());
    }

    #[test]
    fn stale_confirm_does_not_run_old_sql() {
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        state.editor = pgx_edit::editor::EditorState::new("delete from t");
        state.reduce(Action::Run(false));
        assert!(state.pending_confirm.is_some());

        // Buffer edited to a safe statement: confirm runs the new statement.
        state.editor = pgx_edit::editor::EditorState::new("select 1");
        state.reduce(Action::RunConfirmed);
        assert_eq!(
            state.pending_run.expect("new sql runs").sql.trim(),
            "select 1"
        );

        // Buffer edited to another dangerous statement: prompts again.
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        state.editor = pgx_edit::editor::EditorState::new("delete from t");
        state.reduce(Action::Run(false));
        state.editor = pgx_edit::editor::EditorState::new("drop table t");
        state.reduce(Action::RunConfirmed);
        assert!(state.pending_run.is_none());
        assert!(state.pending_confirm.is_some());
    }

    #[test]
    fn quit_warns_once_with_open_transaction() {
        let mut state = AppState {
            txn: "in transaction".into(),
            ..AppState::default()
        };
        state.reduce(Action::Quit);
        assert!(!state.quit);
        assert!(state.quit_pending);
        assert!(state.status_message.contains("open transaction"));
        state.reduce(Action::Quit);
        assert!(state.quit);
    }

    #[test]
    fn quit_is_immediate_when_idle() {
        let mut state = AppState::default();
        state.reduce(Action::Quit);
        assert!(state.quit);
    }

    #[test]
    fn edit_request_and_replace_buffer_update_editor() {
        let mut state = AppState {
            running: true,
            ..AppState::default()
        };
        state.reduce(Action::DbEvent(DbEvent::EditRequest {
            text: "select 1;\n".into(),
        }));
        assert!(!state.running);
        assert_eq!(state.pending_edit.as_deref(), Some("select 1;\n"));
        state.pending_edit = None;
        state.reduce(Action::ReplaceBuffer("select 99;\n".into()));
        assert_eq!(state.editor.buffer.text(), "select 99;\n");
        assert_eq!(state.status_message, "buffer edited");
    }

    #[test]
    fn batch_done_applies_pset_options_and_output_file() {
        let mut vars = pgx_db::meta::Vars::default();
        vars.set_pset("null", Some("∅")).expect("pset null");
        vars.set_pset("border", Some("2")).expect("pset border");
        let mut state = AppState::default();
        state.reduce(Action::DbEvent(DbEvent::BatchDone {
            sets: Vec::new(),
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            vars: Box::new(vars),
            error: None,
            last_sql: None,
            cancelled: false,
            output_file: Some("/tmp/pgx-out.csv".into()),
        }));
        assert_eq!(state.grid.null_text, "∅");
        assert_eq!(state.grid.border, 2);
        assert_eq!(
            state.output_file.as_deref(),
            Some(std::path::Path::new("/tmp/pgx-out.csv"))
        );
    }

    #[test]
    fn result_navigation_cycles_active_sets() {
        let mut first =
            pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO);
        first.columns = vec!["a".into()];
        first.rows = vec![vec![Some("one".into())]];
        let mut second =
            pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO);
        second.columns = vec!["b".into()];
        second.rows = vec![vec![Some("two".into())]];
        let mut state = AppState {
            results: vec![first, second],
            grid: pgx_ui::results::GridState {
                row: 0,
                col: 0,
                top: 0,
                ..pgx_ui::results::GridState::default()
            },
            ..AppState::default()
        };
        assert_eq!(state.active_set().map(|s| s.columns[0].as_str()), Some("a"));
        state.reduce(Action::ResultMove(1));
        assert_eq!(state.result_index, 1);
        assert_eq!(state.status_message, "result 2/2");
        assert_eq!(state.active_set().map(|s| s.columns[0].as_str()), Some("b"));
        state.reduce(Action::ResultMove(1));
        assert_eq!(state.result_index, 0);
        assert_eq!(state.status_message, "result 1/2");
    }

    #[test]
    fn grid_copy_row_handles_empty_result_without_panicking() {
        let mut empty = pgx_db::result::ResultSet::new("SELECT".into(), std::time::Duration::ZERO);
        empty.columns = vec!["a".into()];
        let mut state = AppState {
            results: vec![empty],
            ..AppState::default()
        };
        state.reduce(Action::GridCopyRow);
        assert_eq!(state.status_message, "no row to copy");
        assert!(state.pending_clipboard.is_none());
    }

    #[test]
    fn db_events_normalize_txn_labels() {
        let mut state = AppState::default();
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: Vec::new(),
            elapsed: std::time::Duration::ZERO,
            txn: "InTransaction".into(),
            sql: None,
        }));
        assert_eq!(state.txn, "in transaction");
        state.reduce(Action::DbEvent(DbEvent::Error {
            message: "boom".into(),
            position: None,
            buffer_start: 0,
            txn: "Failed".into(),
        }));
        assert_eq!(state.txn, "failed");
    }

    #[test]
    fn tab_create_focuses_editor() {
        let mut state = AppState {
            focus: Pane::Results,
            ..AppState::default()
        };
        state.reduce(Action::TabCreate);
        assert_eq!(state.focus, Pane::Editor);
    }

    #[test]
    fn resize_is_clamped() {
        let mut state = AppState::default();
        state.reduce(Action::ResizeTree(5.0));
        state.reduce(Action::ResizeEditor(-1.0));
        assert_eq!(state.layout.tree_width, 0.45);
        assert_eq!(state.layout.editor_width, 0.25);
    }

    /// Build a state with the editor text set and a catalog loaded from
    /// the given nodes, then return it with completion refreshed at the end.
    fn completion_state(text: &str, nodes: Vec<pgx_db::catalog::CatalogNode>) -> AppState {
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new(text),
            ..AppState::default()
        };
        let head = state.editor.buffer.len_chars();
        state
            .editor
            .set_selection(pgx_edit::selection::Selection::point(head));
        state.tree_nodes = nodes
            .iter()
            .cloned()
            .map(|node| (node.id.clone(), node))
            .collect();
        state.rebuild_completion_snapshot();
        state.refresh_completion();
        state
    }

    fn table(schema: &str, name: &str) -> pgx_db::catalog::CatalogNode {
        pgx_db::catalog::make_node(
            format!("{schema}.{name}"),
            Some(schema.into()),
            pgx_db::catalog::NodeKind::Table,
            name.into(),
            true,
        )
    }

    fn column(relation: &str, name: &str) -> pgx_db::catalog::CatalogNode {
        pgx_db::catalog::make_node(
            format!("{relation}.{name}"),
            Some(relation.into()),
            pgx_db::catalog::NodeKind::Column,
            name.into(),
            false,
        )
    }

    fn labels(state: &AppState) -> Vec<String> {
        state
            .completion
            .candidates
            .iter()
            .map(|c| c.label.clone())
            .collect()
    }

    // The 30 documented completion scenarios (M7 acceptance criteria).

    #[test]
    fn scenario_01_empty_context_offers_keywords_and_catalog() {
        let state = completion_state("select ", vec![table("public", "users")]);
        assert!(labels(&state).contains(&"SELECT".to_owned()));
        assert!(labels(&state).contains(&"users".to_owned()));
    }

    #[test]
    fn scenario_02_keyword_prefix_filters() {
        let mut state = completion_state("select ", vec![]);
        state.completion.rank("sel");
        assert!(labels(&state).contains(&"SELECT".to_owned()));
    }

    #[test]
    fn scenario_03_after_from_lists_tables() {
        let state = completion_state(
            "select * from ",
            vec![table("public", "users"), table("public", "orders")],
        );
        let labels = labels(&state);
        assert!(labels.contains(&"users".to_owned()));
        assert!(labels.contains(&"orders".to_owned()));
    }

    #[test]
    fn scenario_04_after_join_lists_tables() {
        let state = completion_state("select * from a join ", vec![table("public", "users")]);
        assert!(labels(&state).contains(&"users".to_owned()));
    }

    #[test]
    fn scenario_05_after_from_uppercase_keyword() {
        let state = completion_state("SELECT * FROM ", vec![table("public", "users")]);
        assert!(labels(&state).contains(&"users".to_owned()));
    }

    #[test]
    fn scenario_06_schema_dot_lists_schema_relations() {
        let state = completion_state(
            "select * from public.",
            vec![table("public", "users"), table("public", "orders")],
        );
        let labels = labels(&state);
        assert!(labels.contains(&"users".to_owned()));
        assert!(!labels.contains(&"SELECT".to_owned()));
    }

    #[test]
    fn scenario_07_schema_dot_filters_by_prefix() {
        let mut state = completion_state(
            "select * from public.",
            vec![table("public", "users"), table("public", "orders")],
        );
        // Simulate typing: cursor after `us`.
        state.editor = pgx_edit::editor::EditorState::new("select * from public.us");
        let head = state.editor.buffer.len_chars();
        state
            .editor
            .set_selection(pgx_edit::selection::Selection::point(head));
        state.refresh_completion();
        let labels = labels(&state);
        assert!(labels.contains(&"users".to_owned()));
        assert!(!labels.contains(&"orders".to_owned()));
    }

    #[test]
    fn scenario_08_alias_dot_lists_columns() {
        let state = completion_state(
            "select u. from users u; ",
            vec![column("users", "id"), column("users", "name")],
        );
        let labels = labels(&state);
        assert!(
            labels.contains(&"id".to_owned()) || labels.contains(&"name".to_owned()),
            "expected columns from alias u, got {labels:?}"
        );
    }

    #[test]
    fn scenario_09_alias_as_dot_lists_columns() {
        let state = completion_state(
            "select usr. from users as usr; ",
            vec![column("users", "id")],
        );
        assert!(labels(&state).contains(&"id".to_owned()));
    }

    #[test]
    fn scenario_10_unknown_alias_offers_nothing_specific() {
        let state = completion_state("select zzz. from users", vec![]);
        // Unknown alias and no catalog: schema_items empty.
        assert!(labels(&state).is_empty());
    }

    #[test]
    fn scenario_11_mid_word_is_general() {
        let state = completion_state("sel", vec![]);
        assert!(labels(&state).contains(&"SELECT".to_owned()));
    }

    #[test]
    fn scenario_12_after_semicolon_is_general() {
        let state = completion_state("select 1;\n", vec![table("public", "users")]);
        let labels = labels(&state);
        assert!(labels.contains(&"users".to_owned()));
    }

    #[test]
    fn scenario_13_after_semicolon_from_is_relation() {
        let state = completion_state("select 1;\nselect * from ", vec![table("public", "users")]);
        assert!(labels(&state).contains(&"users".to_owned()));
    }

    #[test]
    fn scenario_14_empty_catalog_still_offers_keywords() {
        let state = completion_state("select ", vec![]);
        assert!(!labels(&state).is_empty());
    }

    #[test]
    fn scenario_15_views_in_from_context() {
        let view = pgx_db::catalog::make_node(
            "public.v".into(),
            Some("public".into()),
            pgx_db::catalog::NodeKind::View,
            "v".into(),
            false,
        );
        let state = completion_state("select * from ", vec![view]);
        assert!(labels(&state).contains(&"v".to_owned()));
    }

    #[test]
    fn scenario_16_columns_not_offered_after_from() {
        let state = completion_state("select * from ", vec![column("public.users", "id")]);
        assert!(!labels(&state).contains(&"id".to_owned()));
    }

    #[test]
    fn scenario_17_function_items_in_general() {
        let func = pgx_db::catalog::make_node(
            "public.count_rows".into(),
            Some("public".into()),
            pgx_db::catalog::NodeKind::Function,
            "count_rows".into(),
            false,
        );
        let state = completion_state("select ", vec![func]);
        assert!(labels(&state).contains(&"count_rows".to_owned()));
    }

    #[test]
    fn scenario_18_accept_replaces_prefix() {
        let mut state = completion_state("select sel", vec![]);
        state.completion.rank("sel");
        if let Some(label) = state.completion.selected_label().map(str::to_owned) {
            state.accept_completion(&label);
        }
        state.completion.close();
        let text = state.editor.buffer.text();
        assert!(text.starts_with("select "), "got {text:?}");
    }

    #[test]
    fn scenario_19_open_state_matches_candidates() {
        let state = completion_state("select 1; -- done\n", vec![]);
        assert_eq!(
            state.completion.open,
            !state.completion.candidates.is_empty()
        );
    }

    #[test]
    fn scenario_20_schema_qualified_alias_dot() {
        let state = completion_state(
            "select o. from public.orders o; ",
            vec![column("public.orders", "id")],
        );
        let labels = labels(&state);
        assert!(labels.contains(&"id".to_owned()), "got {labels:?}");
    }

    #[test]
    fn scenario_21_two_joins_last_alias_wins() {
        let state = completion_state(
            "select o. from users u join orders o on true; ",
            vec![
                column("public.users", "id"),
                column("public.orders", "total"),
            ],
        );
        let labels = labels(&state);
        assert!(labels.contains(&"total".to_owned()), "got {labels:?}");
    }

    #[test]
    fn scenario_22_cursor_mid_buffer_uses_text_before_cursor() {
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new("select * from \nselect 2"),
            ..AppState::default()
        };
        let head = "select * from ".chars().count();
        state
            .editor
            .set_selection(pgx_edit::selection::Selection::point(head));
        state.rebuild_completion_snapshot();
        state.refresh_completion();
        // Empty catalog: no relation candidates; must not panic.
        assert!(labels(&state).is_empty());
    }

    #[test]
    fn scenario_23_ranking_prefers_exact_prefix() {
        let mut state = completion_state("select ", vec![]);
        state.completion.candidates = vec![
            pgx_ui::completion::Candidate {
                label: "zzz_select".into(),
                detail: String::new(),
            },
            pgx_ui::completion::Candidate {
                label: "select".into(),
                detail: String::new(),
            },
        ];
        state.completion.rank("select");
        assert_eq!(state.completion.candidates[0].label, "select");
    }

    #[test]
    fn scenario_24_no_match_empties_list() {
        let mut state = completion_state("select ", vec![]);
        state.completion.rank("qqqqzzz");
        assert!(state.completion.candidates.is_empty());
    }

    #[test]
    fn scenario_25_selection_moves_within_bounds() {
        let mut state = completion_state("select ", vec![]);
        if state.completion.candidates.is_empty() {
            return;
        }
        state.completion.move_selection(true);
        assert!(state.completion.selected < state.completion.candidates.len());
        for _ in 0..(state.completion.candidates.len() + 10) {
            state.completion.move_selection(true);
        }
        assert_eq!(
            state.completion.selected,
            state.completion.candidates.len() - 1
        );
    }

    #[test]
    fn scenario_26_detail_suffix_shows_kind() {
        let state = completion_state("select * from ", vec![table("public", "users")]);
        let detail = state
            .completion
            .candidates
            .iter()
            .find(|c| c.label == "users")
            .map(|c| c.detail.clone());
        assert_eq!(detail.as_deref(), Some("table"));
    }

    #[test]
    fn scenario_27_ranking_is_case_insensitive() {
        let mut state = completion_state("select ", vec![]);
        state.completion.rank("seLe");
        assert!(
            labels(&state)
                .iter()
                .any(|l| l.eq_ignore_ascii_case("select"))
        );
    }

    #[test]
    fn scenario_28_trailing_dot_only_no_prefix() {
        let state = completion_state("select public.", vec![table("public", "users")]);
        assert_eq!(state.completion.prefix, "");
        assert!(labels(&state).contains(&"users".to_owned()));
    }

    #[test]
    fn scenario_29_string_literal_does_not_panic() {
        let state = completion_state("select 'from users' ", vec![table("public", "users")]);
        let _ = &state;
    }

    #[test]
    fn typing_in_insert_mode_opens_completion_popup() {
        use pgx_edit::keymap::Key;
        let mut state = completion_state(
            "select * from ",
            vec![table("public", "users"), column("public.users", "user_id")],
        );
        state.editor.set_mode(pgx_edit::mode::Mode::Insert);
        state.completion.close();
        state.reduce(Action::EditorKey(Key::Char('u')));
        assert!(state.completion.open, "typing should open completion");
        assert_eq!(state.completion.prefix, "u");
        assert!(labels(&state).contains(&"users".to_owned()));
        // After FROM only relations are offered, not keywords or columns.
        assert!(!labels(&state).contains(&"USER".to_owned()));
        assert!(!labels(&state).contains(&"user_id".to_owned()));
        state.reduce(Action::EditorKey(Key::Char('s')));
        assert!(state.completion.open);
        assert_eq!(state.completion.prefix, "us");
        assert!(labels(&state).contains(&"users".to_owned()));
        // Space leaves the identifier and closes the popup.
        state.reduce(Action::EditorKey(Key::Char(' ')));
        assert!(!state.completion.open);
        // Typing again reopens it, and one Esc closes it and exits Insert.
        state.reduce(Action::EditorKey(Key::Char('x')));
        assert!(state.completion.open);
        state.reduce(Action::EditorKey(Key::Esc));
        assert!(!state.completion.open);
        assert_eq!(state.editor.mode, pgx_edit::mode::Mode::Normal);
    }

    #[test]
    fn typing_dot_opens_schema_completion_and_paste_does_not() {
        use pgx_edit::keymap::Key;
        let mut state = completion_state(
            "select * from ",
            vec![table("public", "users"), table("public", "orders")],
        );
        state.editor.set_mode(pgx_edit::mode::Mode::Insert);
        state.completion.close();
        for ch in "public.".chars() {
            state.reduce(Action::EditorKey(Key::Char(ch)));
        }
        assert!(state.completion.open);
        assert!(labels(&state).contains(&"users".to_owned()));
        // Bracketed paste is a single edit and must not open a popup.
        state.editor.set_mode(pgx_edit::mode::Mode::Insert);
        state.completion.close();
        state.reduce(Action::EditorCommand(
            pgx_edit::command::Command::InsertText("use".into()),
        ));
        assert!(!state.completion.open);
    }

    #[test]
    fn scenario_30_empty_buffer_is_general() {
        let state = completion_state("", vec![table("public", "users")]);
        assert!(labels(&state).contains(&"SELECT".to_owned()));
    }
}
