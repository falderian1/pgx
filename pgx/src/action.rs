use crate::config::{Config, SessionSnapshot, SessionTab};
use pgx_db::{
    catalog::CatalogNode,
    completion::{CatalogSnapshot, CompletionKind, keyword_items},
    connections::{Connections, SavedConnection},
    exec::DbEvent,
    grid,
    history::{History, HistoryEntry, mask_secrets},
    macros::Macros,
    meta::Vars,
    result::ResultSet,
    snippets::Snippets,
    splitter,
};
use pgx_edit::{
    command::{self, AwaitChar, Command},
    context::{self, Context},
    editor::EditorState,
    keymap::{GlobalKeymap, Key, Keymap},
    mode::Mode as EditorMode,
    motion::Motion,
};
use pgx_ui::completion::CompletionState;
use pgx_ui::layout::{Divider, LayoutState, Pane};
use pgx_ui::pages::{CONN_NAME, CONN_SAVE_ROW, CONN_URL, ConnectionForm, Page, PanelTab};
use pgx_ui::picker::{PickerItem, PickerState};

fn command_item(value: &str, label: &str, preview: &str) -> PickerItem {
    PickerItem {
        label: label.to_owned(),
        value: value.to_owned(),
        preview: preview.to_owned(),
        hint: preview.split(" · ").next().unwrap_or("").to_owned(),
    }
}
use pgx_ui::results::GridState;
use pgx_ui::tabs::TabsState;
use pgx_ui::tree::{TreeNode, TreeState};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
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

/// Prompt state while filling `{name}` placeholders from a snippet.
#[derive(Debug, Clone)]
pub struct SnippetPrompt {
    pub template: String,
    pub names: Vec<String>,
    pub values: Vec<(String, String)>,
    pub index: usize,
}

impl SnippetPrompt {
    pub fn current_name(&self) -> &str {
        self.names.get(self.index).map_or("", String::as_str)
    }
}

/// Saved EXPLAIN plan for history/compare.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedPlan {
    pub sql: String,
    pub at: u64,
    pub text: String,
}

/// Snapshot of a result grid pinned for later viewing/compare.
#[derive(Debug, Clone)]
pub struct PinnedResult {
    pub name: String,
    pub sets: Vec<ResultSet>,
    pub result_sql: Option<String>,
}

/// One staged inline edit (SQL statement generated from a grid cell edit).
#[derive(Debug, Clone, PartialEq)]
pub struct DataEdit {
    pub sql: String,
    pub row: usize,
    pub col: usize,
    pub old: Option<String>,
    pub new: Option<String>,
    /// Full row snapshot for staged deletes so rollback can restore it.
    pub removed_row: Option<Vec<Option<String>>>,
}

/// Active prompt for editing one cell value in the results grid.
#[derive(Debug, Clone)]
pub struct DataEditPrompt {
    pub row: usize,
    pub col: usize,
    pub table: String,
    pub column: String,
    pub key_column: String,
    pub key_value: Option<String>,
}

/// Portable UI config bundle for `:config export`/`:config import`.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct PortableConfig {
    #[serde(default)]
    pub keymap_overrides: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub macros: Macros,
}

#[derive(Debug, Clone)]
pub struct ExportDialog {
    pub format: pgx_db::export::Format,
    pub path: String,
    pub field: usize,
    pub recent_selected: usize,
}

#[derive(Debug, Clone)]
pub struct SnippetEdit {
    pub original: Option<String>,
    pub field: usize,
    pub name: String,
    pub body: String,
    pub description: String,
}

#[derive(Debug, Clone)]
pub struct SnippetManagerState {
    pub selected: usize,
    pub editing: Option<SnippetEdit>,
}

#[derive(Debug, Clone)]
pub struct KeymapEditorState {
    pub selected: usize,
    pub capturing: bool,
    pub captured: Vec<Key>,
    pub conflict: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct MacroManagerState {
    pub selected: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyDirection {
    Import,
    Export,
}

#[derive(Debug, Clone)]
pub struct CopyWizardState {
    pub direction: CopyDirection,
    pub format: pgx_db::export::Format,
    pub table: String,
    pub path: String,
    pub columns: String,
    pub field: usize,
    pub preview: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CopyRequest {
    pub direction: CopyDirection,
    pub format: pgx_db::export::Format,
    pub table: String,
    pub path: String,
    pub columns: String,
}

#[derive(Debug, Clone)]
pub struct MacroRecording {
    pub name: String,
    pub body: String,
}

#[derive(Debug, Clone)]
pub struct SchemaDiffRequest {
    pub left: String,
    pub right: String,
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
    LayoutDragStart(Divider),
    LayoutDragEnd,
    EditorKey(Key),
    EditorScroll(i16),
    EditorScrollHorizontal(i16),
    EditorPointer {
        index: usize,
        extend: bool,
    },
    EditorCommand(Command),
    SpacePrefix,
    Run(bool),
    #[allow(dead_code)]
    RunConfirmed,
    ConfirmDangerous,
    CancelDangerous,
    CancelConnect,
    ExportDialogOpen(pgx_db::export::Format),
    ExportDialogField(bool),
    ExportDialogValue(bool),
    ExportDialogChar(char),
    ExportDialogBackspace,
    ExportDialogRecent(bool),
    ExportDialogSubmit,
    ExportDialogCancel,
    CopyWizardOpen,
    CopyWizardField(bool),
    CopyWizardChar(char),
    CopyWizardBackspace,
    CopyWizardCycleDirection,
    CopyWizardCycleFormat,
    CopyWizardSubmit,
    CopyWizardCancel,
    CancelCopy,
    SnippetManagerOpen,
    SnippetManagerMove(bool),
    SnippetManagerNew,
    SnippetManagerEdit,
    SnippetManagerDelete,
    SnippetManagerField(bool),
    SnippetManagerChar(char),
    SnippetManagerBackspace,
    SnippetManagerSave,
    SnippetManagerCancel,
    KeymapEditorOpen,
    KeymapEditorMove(bool),
    KeymapEditorCaptureStart,
    KeymapEditorCaptureKey(Key),
    KeymapEditorClear,
    KeymapEditorReset,
    KeymapEditorCancel,
    MacroManagerOpen,
    MacroManagerMove(bool),
    MacroManagerPlay,
    MacroManagerDelete,
    MacroManagerRecordToggle,
    MacroManagerCancel,
    MacroStop,
    HelpOpen,
    HelpClose,
    HelpTab(pgx_ui::help::HelpTab),
    HelpNextTab(bool),
    HelpScroll(isize),
    HelpGoto(bool),
    HelpSearchStart,
    HelpSearchChar(char),
    HelpSearchBackspace,
    HelpSearchSubmit,
    HelpSearchCancel,
    CancelQuery,
    Reconnect,
    ReconnectTick,
    DbEvent(DbEvent),
    NotificationsFilterStart,
    NotificationsFilterChar(char),
    NotificationsFilterBackspace,
    NotificationsFilterSubmit,
    NotificationsFilterCancel,
    NotificationsClear,
    GridMove {
        drow: i32,
        dcol: i32,
    },
    GridGoto(bool),
    GridScroll(i32),
    GridViewportScroll(i32),
    GridToggleCollapse,
    GridColumn(bool),
    GridSort,
    GridSortReset,
    GridPrefix,
    GridSearchStart,
    GridSearchChar(char),
    GridSearchBackspace,
    GridSearchSubmit,
    GridNextMatch(bool),
    GridCancel,
    GridToggleExpanded,
    GridToggleFreeze,
    GridToggleFilterOnly,
    GridToggleRowNumbers,
    GridAutoFitColumn(usize),
    GridDragStart(usize),
    GridDragAnchor(u16),
    GridDragEnd,
    GridPointer {
        row: usize,
        col: usize,
    },
    GridSetPointer {
        set: usize,
        row: usize,
        col: usize,
    },
    GridResize {
        col: usize,
        delta: i16,
    },
    PickerOpenColumns,
    PickerOpenPlans,
    PickerOpenPinned,
    PickerOpenThemes,
    PickerOpenRecentFiles,
    PickerOpenStartup,
    GridPinResult,
    DataEditCell,
    DataDeleteRow,
    DataEditCommit,
    DataEditRollback,
    ComparePlans,
    ShowLineage,
    GridCopyCell,
    GridCopyRow,
    GridCopyFormat(pgx_db::export::Format),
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
    PagerSearchToggleRegex,
    PagerSearchToggleCase,
    PagerNextMatch(bool),
    GridInspect(bool),
    ContextOpen {
        x: u16,
        y: u16,
    },
    ContextMove(bool),
    ContextSelect(usize),
    ContextAccept,
    ContextClose,
    EditorSelectWord(usize),
    SetTheme(String),
    ExportTo(pgx_db::export::Format, String),
    TreeMove {
        down: bool,
    },
    TreeGoto {
        end: bool,
    },
    TreePrefix,
    TreePointer {
        index: usize,
    },
    TreeViewportScroll(i16),
    TreeScrollHorizontal(i16),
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
    SchemaMapPan {
        dx: i16,
        dy: i16,
    },
    SchemaMapZoom(i8),
    SchemaMapReset,
    SchemaMapFit,
    SchemaMapCycleFocus,
    SchemaMapToggleEdgeLabels,
    SchemaMapToggleLayout,
    SchemaMapOpenInTree,
    SchemaMapDrag {
        x: u16,
        y: u16,
    },
    SchemaMapDragEnd,
    SchemaContextOpen {
        x: u16,
        y: u16,
        table: usize,
    },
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
    TabRenameStart,
    TabSwitch(usize),
    TabClose,
    PageSwitch(Page),
    PanelSwitch(PanelTab),
    HistoryMove(bool),
    HistorySelect(usize),
    HistoryOpen,
    HistoryCopy,
    HistoryToggleScope,
    HistoryTogglePin,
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
    ConnDuplicate,
    ConnRename,
    ConnTest,
    ConnCopyHandle,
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

/// One captured LISTEN/NOTIFY message for the MESSAGES inbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyMessage {
    pub channel: String,
    pub payload: String,
}

#[derive(Debug)]
pub struct AppState {
    pub focus: Pane,
    pub mode: Mode,
    pub command: String,
    pub layout: LayoutState,
    pub editor: EditorState,
    /// Direct plain-text editing in the SQL editor instead of Helix modes.
    pub casual_editing: bool,
    pub keymap: Keymap,
    pub global_keymap: GlobalKeymap,
    pub key_prefix: Vec<Key>,
    pub await_char: Option<AwaitChar>,
    pub pane_prefix: bool,
    pub space_prefix: bool,
    pub connected: bool,
    pub connection_lost: bool,
    pub connection_label: String,
    /// Host/user/port/db/sslmode fingerprint used as history connection tag.
    pub connection_identity: String,
    pub snippet_prompt: Option<SnippetPrompt>,
    pub running: bool,
    pub txn: String,
    pub status_message: String,
    pub results: Vec<ResultSet>,
    /// Active result set when one run returns several statements.
    pub result_index: usize,
    pub grid: GridState,
    pub grid_prefix: bool,
    /// Column currently being resize-dragged, so the target border does not
    /// shift under the pointer as the width changes.
    pub grid_drag_col: Option<usize>,
    /// Pointer x and starting column width captured when the drag began.
    pub grid_drag_origin: Option<(u16, u16)>,
    /// Split divider currently being dragged, so fast pointer moves stay glued.
    pub layout_drag: Option<Divider>,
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
    pub notifications: Vec<NotifyMessage>,
    pub notify_filter: String,
    pub notifications_filtering: bool,
    pub toasts: pgx_ui::toast::ToastState,
    pub pending_connect: Option<String>,
    pub connecting: bool,
    pub connect_started: Option<std::time::Instant>,
    pub connect_label: String,
    pub pending_cancel_connect: bool,
    pub pending_cancel: bool,
    pub vars: Vars,
    pub tree: TreeState,
    pub tree_filtering: bool,
    pub tree_prefix: bool,
    pub editor_searching: bool,
    pub editor_search: String,
    pub editor_search_regex: bool,
    pub editor_search_replacing: bool,
    pub editor_search_replacement: String,
    pub help_tab: pgx_ui::help::HelpTab,
    pub last_connection: Option<String>,
    pub column_widths: BTreeMap<String, Vec<usize>>,
    pub custom_theme: Option<pgx_ui::theme::Theme>,
    pub theme_preview_original: Option<String>,
    pub sessions: BTreeMap<String, SessionSnapshot>,
    pub recent_export_dirs: Vec<String>,
    pub recent_files: Vec<String>,
    pub keymap_overrides: BTreeMap<String, Vec<String>>,
    pub syntax_hints: bool,
    pub export_dialog: Option<ExportDialog>,
    pub copy_wizard: Option<CopyWizardState>,
    pub pending_copy: Option<CopyRequest>,
    pub copy_running: bool,
    pub pending_cancel_copy: bool,
    pub snippet_manager: Option<SnippetManagerState>,
    pub keymap_editor: Option<KeymapEditorState>,
    pub macro_manager: Option<MacroManagerState>,
    pub macros: Macros,
    pub macros_path: Option<PathBuf>,
    pub macro_recording: Option<MacroRecording>,
    pub pending_conn_test: Option<SavedConnection>,
    pub pending_schema_diff: Option<SchemaDiffRequest>,
    pub notifications_unseen: usize,
    pub saved_plans: Vec<SavedPlan>,
    pub pinned_results: Vec<PinnedResult>,
    pub data_edits: Vec<DataEdit>,
    pub data_edit_prompt: Option<DataEditPrompt>,
    pub data_edit_commit_running: bool,
    pub reconnect_remaining: u8,
    pub last_connected_at: Option<u64>,
    pub pending_reconnect: bool,
    pub tree_nodes: HashMap<String, CatalogNode>,
    /// Nodes whose children were fetched or bulk-loaded completely.
    pub tree_loaded: HashSet<String>,
    pub pending_tree_refresh: bool,
    pub pending_tree_detail: Option<String>,
    pub pending_tree_children: Option<String>,
    pub schema_graph: pgx_db::schema_graph::SchemaGraph,
    pub schema_map: pgx_ui::schema_map::SchemaMapState,
    pub pending_graph_refresh: bool,
    pub pending_catalog_refresh: bool,
    pub schema_drag: Option<(u16, u16)>,
    pub schema_menu_target: Option<usize>,
    pub completion: CompletionState,
    /// Context key of the cached completion candidate pool.
    pub completion_key: Option<String>,
    pub catalog: CatalogSnapshot,
    pub history: History,
    pub history_path: Option<PathBuf>,
    pub picker: PickerState,
    pub picker_mode: PickerMode,
    /// Most recently accepted command-palette values (top of next palette).
    pub command_recents: Vec<String>,
    pub tabs: TabsState,
    /// Per-tab editor state (undo history, selection) for inactive tabs.
    pub tab_editors: Vec<Option<EditorState>>,
    pub theme: pgx_ui::theme::Theme,
    pub theme_name: String,
    pub context: pgx_ui::context_menu::ContextMenu,
    pub last_click: Option<(std::time::Instant, u16, u16)>,
    pub snippets: Snippets,
    pub snippets_path: Option<PathBuf>,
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
    /// Where Settings changes are persisted; `None` disables config writes.
    pub config_path: Option<PathBuf>,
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
    Connections,
    Columns,
    Plans,
    PinnedResults,
    Themes,
    RecentFiles,
}

fn binding_scope(id: &str) -> &str {
    id.split_once('.')
        .map(|(scope, _)| scope)
        .unwrap_or("editor")
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            focus: Pane::Editor,
            mode: Mode::Normal,
            command: String::new(),
            layout: LayoutState::default(),
            editor: EditorState::new("-- pgx\nselect 1;\n"),
            casual_editing: false,
            keymap: Keymap::normal(),
            global_keymap: GlobalKeymap::default(),
            key_prefix: Vec::new(),
            await_char: None,
            pane_prefix: false,
            space_prefix: false,
            connected: false,
            connection_lost: false,
            connection_label: "not connected".into(),
            connection_identity: "not connected".into(),
            snippet_prompt: None,
            running: false,
            txn: "idle".into(),
            status_message: "ready".into(),
            results: Vec::new(),
            result_index: 0,
            grid: GridState::default(),
            grid_prefix: false,
            grid_drag_col: None,
            grid_drag_origin: None,
            layout_drag: None,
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
            notifications: Vec::new(),
            notify_filter: String::new(),
            notifications_filtering: false,
            toasts: pgx_ui::toast::ToastState::default(),
            pending_connect: None,
            connecting: false,
            connect_started: None,
            connect_label: String::new(),
            pending_cancel_connect: false,
            pending_cancel: false,
            vars: Vars::default(),
            tree: TreeState::default(),
            tree_filtering: false,
            tree_prefix: false,
            editor_searching: false,
            editor_search: String::new(),
            editor_search_regex: false,
            editor_search_replacing: false,
            editor_search_replacement: String::new(),
            help_tab: pgx_ui::help::HelpTab::Keys,
            last_connection: None,
            column_widths: BTreeMap::new(),
            custom_theme: None,
            theme_preview_original: None,
            sessions: BTreeMap::new(),
            recent_export_dirs: Vec::new(),
            recent_files: Vec::new(),
            keymap_overrides: BTreeMap::new(),
            syntax_hints: false,
            export_dialog: None,
            copy_wizard: None,
            pending_copy: None,
            copy_running: false,
            pending_cancel_copy: false,
            snippet_manager: None,
            keymap_editor: None,
            macro_manager: None,
            macros: Macros::default(),
            macros_path: None,
            macro_recording: None,
            pending_conn_test: None,
            pending_schema_diff: None,
            notifications_unseen: 0,
            saved_plans: Vec::new(),
            pinned_results: Vec::new(),
            data_edits: Vec::new(),
            data_edit_prompt: None,
            data_edit_commit_running: false,
            reconnect_remaining: 0,
            last_connected_at: None,
            pending_reconnect: false,
            tree_nodes: HashMap::new(),
            tree_loaded: HashSet::new(),
            pending_tree_refresh: false,
            pending_tree_detail: None,
            pending_tree_children: None,
            schema_graph: pgx_db::schema_graph::SchemaGraph::default(),
            schema_map: pgx_ui::schema_map::SchemaMapState::default(),
            pending_graph_refresh: false,
            pending_catalog_refresh: false,
            schema_drag: None,
            schema_menu_target: None,
            completion: CompletionState::default(),
            completion_key: None,
            catalog: CatalogSnapshot::default(),
            history: History::default(),
            history_path: History::default_path(),
            picker: PickerState::default(),
            picker_mode: PickerMode::None,
            command_recents: Vec::new(),
            tabs: {
                let mut tabs = TabsState::default();
                tabs.create();
                tabs
            },
            tab_editors: Vec::new(),
            snippets: Snippets::default(),
            snippets_path: None,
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
            config_path: None,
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
        let follow_cursor = !matches!(
            action,
            Action::EditorScroll(_) | Action::EditorScrollHorizontal(_)
        );
        if !matches!(action, Action::Quit | Action::Tick | Action::Redraw) {
            self.quit_pending = false;
        }
        match action {
            Action::Focus(pane) => {
                self.focus = pane;
                self.layout_drag = None;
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
                if mode != Mode::Command
                    && (self.snippet_prompt.is_some() || self.data_edit_prompt.is_some())
                {
                    self.snippet_prompt = None;
                    self.data_edit_prompt = None;
                    self.command.clear();
                }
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
                    if self.snippet_prompt.is_some() {
                        self.submit_snippet_prompt();
                    } else if self.data_edit_prompt.is_some() {
                        self.submit_data_edit_prompt();
                    } else {
                        let command = self.command.trim().to_owned();
                        self.command.clear();
                        self.mode = Mode::Normal;
                        self.submit_command(&command);
                    }
                    self.dirty = true;
                }
            }
            Action::ResizeTree(width) => {
                self.layout.tree_width = width.clamp(
                    pgx_ui::layout::TREE_WIDTH_MIN,
                    pgx_ui::layout::TREE_WIDTH_MAX,
                );
                self.dirty = true;
            }
            Action::ResizeEditor(width) => {
                self.layout.editor_height = width.clamp(
                    pgx_ui::layout::EDITOR_HEIGHT_MIN,
                    pgx_ui::layout::EDITOR_HEIGHT_MAX,
                );
                self.dirty = true;
            }
            Action::LayoutDragStart(divider) => {
                self.layout_drag = Some(divider);
                self.dirty = true;
            }
            Action::LayoutDragEnd => {
                self.layout_drag = None;
                self.dirty = true;
            }
            Action::NotificationsFilterStart => {
                self.notifications_filtering = true;
                self.dirty = true;
            }
            Action::NotificationsFilterChar(ch) => {
                if self.notifications_filtering {
                    self.notify_filter.push(ch);
                    self.dirty = true;
                }
            }
            Action::NotificationsFilterBackspace => {
                if self.notifications_filtering {
                    self.notify_filter.pop();
                    self.dirty = true;
                }
            }
            Action::NotificationsFilterSubmit => {
                self.notifications_filtering = false;
                self.dirty = true;
            }
            Action::NotificationsFilterCancel => {
                self.notifications_filtering = false;
                self.notify_filter.clear();
                self.dirty = true;
            }
            Action::NotificationsClear => {
                self.notifications.clear();
                self.notifications_unseen = 0;
                self.notify_filter.clear();
                self.notifications_filtering = false;
                self.status_message = "notifications cleared".into();
                self.dirty = true;
            }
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
            }
            Action::GridToggleRowNumbers => {
                self.grid.show_rownums = !self.grid.show_rownums;
                self.status_message = format!(
                    "row numbers: {}",
                    if self.grid.show_rownums { "on" } else { "off" }
                );
                self.persist_settings();
                self.dirty = true;
            }
            Action::GridDragStart(col) => {
                self.grid_drag_col = Some(col);
                self.grid_drag_origin = None;
                self.dirty = true;
            }
            Action::GridDragAnchor(x) => {
                if let Some(col) = self.grid_drag_col {
                    let width = self.grid.widths.get(col).copied().unwrap_or(14);
                    self.grid_drag_origin = Some((x, width.min(80) as u16));
                }
            }
            Action::GridDragEnd => {
                self.grid_drag_origin = None;
                if self.grid_drag_col.take().is_some() {
                    self.remember_grid_widths();
                }
                self.dirty = true;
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
            }
            Action::GridPointer { row, col } => {
                self.grid.manual_scroll = false;
                self.grid.row = row;
                self.grid.col = col;
                self.grid.detail_scroll = 0;
                self.clamp_grid();
                self.sync_combined_scroll();
                self.dirty = true;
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
            }
            Action::GridResize { col, delta } => {
                if let Some(width) = self.grid.widths.get_mut(col) {
                    *width = (*width as i32 + delta as i32).clamp(6, 80) as usize;
                    self.remember_grid_widths();
                    self.dirty = true;
                }
            }
            Action::PickerOpenColumns => self.open_column_picker(),
            Action::PickerOpenPlans => self.open_plans_picker(),
            Action::PickerOpenPinned => self.open_pinned_picker(),
            Action::PickerOpenThemes => self.open_themes_picker(),
            Action::PickerOpenRecentFiles => self.open_recent_files_picker(),
            Action::PickerOpenStartup => self.open_startup_picker(),
            Action::GridPinResult => self.pin_current_result(),
            Action::DataEditCell => self.begin_data_edit(),
            Action::DataDeleteRow => self.delete_selected_row(),
            Action::DataEditCommit => self.commit_data_edits(),
            Action::DataEditRollback => self.rollback_data_edits(),
            Action::ComparePlans => self.compare_plans(),
            Action::ShowLineage => self.show_lineage(),
            Action::GridCopyCell => {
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
            }
            Action::GridInspect(open) => {
                self.grid.inspecting = open;
                if open {
                    self.grid.detail_scroll = 0;
                }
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
            }
            Action::SetTheme(name) => {
                self.theme = self.theme_by_name(&name);
                self.theme_name = name.clone();
                self.status_message = format!("theme: {name}");
                self.persist_settings();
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
                            id: "copy_tsv",
                            label: "copy as TSV",
                        },
                        pgx_ui::context_menu::Item {
                            id: "copy_json",
                            label: "copy as JSON",
                        },
                        pgx_ui::context_menu::Item {
                            id: "copy_md",
                            label: "copy as Markdown",
                        },
                        pgx_ui::context_menu::Item {
                            id: "copy_sql",
                            label: "copy as SQL INSERT",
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
                    Some("copy_tsv") => {
                        self.reduce(Action::GridCopyFormat(pgx_db::export::Format::Tsv))
                    }
                    Some("copy_json") => {
                        self.reduce(Action::GridCopyFormat(pgx_db::export::Format::Json))
                    }
                    Some("copy_md") => {
                        self.reduce(Action::GridCopyFormat(pgx_db::export::Format::Markdown))
                    }
                    Some("copy_sql") => {
                        self.reduce(Action::GridCopyFormat(pgx_db::export::Format::Sql))
                    }
                    Some("export") => self.reduce(Action::GridExport(pgx_db::export::Format::Csv)),
                    Some("schema_query") => self.reduce(Action::SchemaMapQuery),
                    Some("schema_copy_table") => {
                        let copied = target
                            .and_then(|i| self.schema_graph.tables.get(i))
                            .map(|table| format!("{}.{}", table.schema, table.name));
                        if let Some(name) = copied {
                            self.copy_out(name, "copied table name");
                        }
                    }
                    Some("schema_copy_select") => {
                        let copied =
                            target
                                .and_then(|i| self.schema_graph.tables.get(i))
                                .map(|table| {
                                    format!(
                                        "SELECT * FROM {}.{} LIMIT 100;",
                                        quote_identifier(&table.schema),
                                        quote_identifier(&table.name)
                                    )
                                });
                        if let Some(sql) = copied {
                            self.copy_out(sql, "copied SELECT");
                        }
                    }
                    Some("schema_copy_quoted") => {
                        let copied =
                            target
                                .and_then(|i| self.schema_graph.tables.get(i))
                                .map(|table| {
                                    format!(
                                        "{}.{}",
                                        quote_identifier(&table.schema),
                                        quote_identifier(&table.name)
                                    )
                                });
                        if let Some(name) = copied {
                            self.copy_out(name, "copied quoted identifier");
                        }
                    }
                    Some("schema_open_tree") => self.reduce(Action::SchemaMapOpenInTree),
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
                    self.pager.scroll_visual(
                        delta,
                        self.pager_visible_rows(),
                        self.pager_visible_cols(),
                    );
                    self.dirty = true;
                }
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
                self.tree.manual_scroll = false;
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
                    self.tree.manual_scroll = false;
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
                    self.tree.manual_scroll = false;
                    self.clamp_tree();
                    self.dirty = true;
                }
            }
            Action::TreeViewportScroll(delta) => {
                let height = self.tree_height();
                self.tree.scroll_view(height, delta);
                self.dirty = true;
            }
            Action::TreeScrollHorizontal(delta) => {
                let view_w = self.layout_rects().map_or(20, |rects| {
                    usize::from(rects.tree.width.saturating_sub(2)).max(1)
                });
                self.tree.scroll_horizontal(delta, view_w);
                self.dirty = true;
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
                    self.tree.manual_scroll = false;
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
                    self.tree.manual_scroll = false;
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
                self.tree.manual_scroll = false;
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
                    return;
                }
                self.picker.set_items(items, "snippets");
                self.picker.open = true;
                self.picker_mode = PickerMode::Snippets;
                self.dirty = true;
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
                    if self.picker_mode == PickerMode::Themes
                        && let Some(name) =
                            self.picker.selected_item().map(|item| item.value.clone())
                    {
                        self.theme = self.theme_by_name(&name);
                        self.theme_name = name;
                    }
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
                            let names = snippet_placeholders(&body);
                            if names.is_empty() {
                                self.insert_text(&body);
                            } else {
                                self.command.clear();
                                self.mode = Mode::Command;
                                self.status_message = format!("fill {{{}}}", names[0]);
                                self.snippet_prompt = Some(SnippetPrompt {
                                    template: body,
                                    names,
                                    values: Vec::new(),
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
                            self.grid.expanded = false;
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
            }
            Action::PickerCancel => {
                if self.picker_mode == PickerMode::Themes
                    && let Some(original) = self.theme_preview_original.take()
                {
                    self.theme = self.theme_by_name(&original);
                    self.theme_name = original.clone();
                    self.status_message = format!("theme: {original}");
                }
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
                self.save_active_editor();
                self.tabs.create();
                self.tab_editors.resize_with(self.tabs.len(), || None);
                self.load_active_tab();
                self.focus = Pane::Editor;
                self.status_message = "tab created".into();
                self.dirty = true;
            }
            Action::TabRenameStart => {
                self.sync_active_tab();
                self.command = "rename ".into();
                self.mode = Mode::Command;
                self.status_message = "type tab name · Enter save · Esc cancel".into();
                self.dirty = true;
            }
            Action::TabSwitch(index) => {
                if index >= self.tabs.len() {
                    self.status_message = format!("no tab {} — Space n creates one", index + 1);
                    self.dirty = true;
                    return;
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
            }
            Action::PanelSwitch(tab) => {
                self.panel_tab = tab;
                if tab == PanelTab::Output {
                    self.notifications_unseen = 0;
                }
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
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    self.last_connection = Some(entry.name.clone());
                    self.pending_connect_saved = Some(entry.clone());
                    self.status_message = format!("connecting {}", entry.name);
                    self.persist_settings();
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
            Action::ConnDuplicate => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    let base = entry.name.clone();
                    let mut index = 2;
                    let mut name = format!("{base}-{index}");
                    while self.connections.get(&name).is_some() {
                        index += 1;
                        name = format!("{base}-{index}");
                    }
                    let mut copy = entry;
                    copy.name = name.clone();
                    self.connections.upsert(copy);
                    if let Some(position) = self
                        .connections
                        .entries()
                        .iter()
                        .position(|candidate| candidate.name == name)
                    {
                        self.conn_selected = position;
                    }
                    self.status_message = match self.persist_connections() {
                        Ok(()) => format!("duplicated as {name}"),
                        Err(error) => format!("save failed: {error}"),
                    };
                } else {
                    self.status_message = "no saved connection".into();
                }
                self.dirty = true;
            }
            Action::ConnRename => {
                self.clamp_conn();
                let selected = self
                    .connections
                    .entries()
                    .get(self.conn_selected)
                    .map(|entry| entry.name.clone());
                match selected {
                    Some(name) => {
                        self.mode = Mode::Command;
                        self.command = "conn rename ".into();
                        self.status_message = format!("rename {name}: type new name · Enter save");
                    }
                    None => self.status_message = "no saved connection".into(),
                }
                self.dirty = true;
            }
            Action::ConnTest => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    self.status_message = format!("testing {}", entry.name);
                    self.pending_conn_test = Some(entry);
                } else {
                    self.status_message = "no saved connection to test".into();
                }
                self.dirty = true;
            }
            Action::ConnCopyHandle => {
                self.clamp_conn();
                if let Some(entry) = self.connections.entries().get(self.conn_selected).cloned() {
                    self.copy_out(entry.handle(), "copied connection handle");
                } else {
                    self.status_message = "no saved connection".into();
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
            Action::ConfirmDangerous => {
                if let Some(request) = self.pending_confirm.take() {
                    self.launch_request(request);
                }
                self.dirty = true;
            }
            Action::CancelDangerous => {
                if self.pending_confirm.take().is_some() {
                    self.status_message = "cancelled".into();
                    self.dirty = true;
                }
            }
            Action::CancelConnect => {
                if self.connecting {
                    self.pending_cancel_connect = true;
                    self.status_message = "cancelling connect".into();
                    self.dirty = true;
                } else {
                    self.status_message = "not connecting".into();
                    self.dirty = true;
                }
            }
            Action::ExportDialogOpen(format) => {
                self.open_export_dialog(format);
                self.dirty = true;
            }
            Action::ExportDialogField(down) => {
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.field = if down {
                        (dialog.field + 1) % 3
                    } else {
                        (dialog.field + 2) % 3
                    };
                }
                self.dirty = true;
            }
            Action::ExportDialogValue(forward) => {
                if let Some(dialog) = self.export_dialog.as_mut() {
                    match dialog.field {
                        0 => {
                            let formats = [
                                pgx_db::export::Format::Csv,
                                pgx_db::export::Format::Tsv,
                                pgx_db::export::Format::Json,
                                pgx_db::export::Format::Markdown,
                                pgx_db::export::Format::Sql,
                            ];
                            let index = formats
                                .iter()
                                .position(|format| *format == dialog.format)
                                .unwrap_or(0);
                            let next = if forward {
                                (index + 1) % formats.len()
                            } else {
                                (index + formats.len() - 1) % formats.len()
                            };
                            dialog.format = formats[next];
                            if let Some(path) = dialog.path.rsplit_once('.').map(|(stem, _)| stem) {
                                dialog.path = format!("{path}.{}", dialog.format.extension());
                            }
                        }
                        2 => {
                            let count = self.recent_export_dirs.len();
                            if count > 0 {
                                dialog.recent_selected = if forward {
                                    (dialog.recent_selected + 1).min(count - 1)
                                } else {
                                    dialog.recent_selected.saturating_sub(1)
                                };
                            }
                        }
                        _ => {}
                    }
                }
                self.dirty = true;
            }
            Action::ExportDialogChar(ch) => {
                if let Some(dialog) = self.export_dialog.as_mut()
                    && dialog.field == 1
                    && !ch.is_control()
                {
                    dialog.path.push(ch);
                }
                self.dirty = true;
            }
            Action::ExportDialogBackspace => {
                if let Some(dialog) = self.export_dialog.as_mut()
                    && dialog.field == 1
                {
                    dialog.path.pop();
                }
                self.dirty = true;
            }
            Action::ExportDialogRecent(down) => {
                let count = self.recent_export_dirs.len();
                let Some(dialog) = self.export_dialog.as_mut() else {
                    self.dirty = true;
                    return;
                };
                if count == 0 {
                    self.dirty = true;
                    return;
                }
                dialog.recent_selected = if down {
                    (dialog.recent_selected + 1).min(count - 1)
                } else {
                    dialog.recent_selected.saturating_sub(1)
                };
                if let Some(dir) = self.recent_export_dirs.get(dialog.recent_selected) {
                    let filename = std::path::Path::new(&dialog.path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("export.{}", dialog.format.extension()));
                    dialog.path = format!("{}/{filename}", dir.trim_end_matches('/'));
                }
                self.dirty = true;
            }
            Action::ExportDialogSubmit => {
                if let Some(dialog) = &self.export_dialog {
                    if dialog.path.trim().is_empty() {
                        self.status_message = "export path required".into();
                    } else {
                        let format = dialog.format;
                        let path = dialog.path.clone();
                        self.export_dialog = None;
                        self.remember_export_dir(&path);
                        self.start_export(format, path);
                    }
                }
                self.dirty = true;
            }
            Action::ExportDialogCancel => {
                self.export_dialog = None;
                self.dirty = true;
            }
            Action::CopyWizardOpen => {
                self.open_copy_wizard();
                self.dirty = true;
            }
            Action::CopyWizardField(down) => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    wizard.field = if down {
                        (wizard.field + 1) % 5
                    } else {
                        (wizard.field + 4) % 5
                    };
                }
                self.dirty = true;
            }
            Action::CopyWizardChar(ch) => {
                if let Some(wizard) = self.copy_wizard.as_mut()
                    && matches!(wizard.field, 2..=4)
                    && !ch.is_control()
                {
                    match wizard.field {
                        2 => wizard.table.push(ch),
                        3 => wizard.path.push(ch),
                        _ => wizard.columns.push(ch),
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
            }
            Action::CopyWizardBackspace => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    match wizard.field {
                        2 => {
                            wizard.table.pop();
                        }
                        3 => {
                            wizard.path.pop();
                        }
                        4 => {
                            wizard.columns.pop();
                        }
                        _ => {}
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
            }
            Action::CopyWizardCycleDirection => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    wizard.direction = match wizard.direction {
                        CopyDirection::Import => CopyDirection::Export,
                        CopyDirection::Export => CopyDirection::Import,
                    };
                    if wizard.direction == CopyDirection::Import
                        && !matches!(
                            wizard.format,
                            pgx_db::export::Format::Csv | pgx_db::export::Format::Tsv
                        )
                    {
                        wizard.format = pgx_db::export::Format::Csv;
                    }
                    if wizard.path.is_empty() {
                        wizard.path = format!("export.{}", wizard.format.extension());
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
            }
            Action::CopyWizardCycleFormat => {
                if let Some(wizard) = self.copy_wizard.as_mut() {
                    let formats: &[pgx_db::export::Format] = match wizard.direction {
                        CopyDirection::Import => {
                            &[pgx_db::export::Format::Csv, pgx_db::export::Format::Tsv]
                        }
                        CopyDirection::Export => &[
                            pgx_db::export::Format::Csv,
                            pgx_db::export::Format::Tsv,
                            pgx_db::export::Format::Json,
                            pgx_db::export::Format::Markdown,
                            pgx_db::export::Format::Sql,
                        ],
                    };
                    let index = formats
                        .iter()
                        .position(|format| *format == wizard.format)
                        .unwrap_or(0);
                    wizard.format = formats[(index + 1) % formats.len()];
                    if !wizard.path.is_empty()
                        && let Some((stem, _)) = wizard.path.rsplit_once('.')
                    {
                        wizard.path = format!("{stem}.{}", wizard.format.extension());
                    }
                }
                self.refresh_copy_preview();
                self.dirty = true;
            }
            Action::CopyWizardSubmit => {
                if let Some(wizard) = self.copy_wizard.clone() {
                    let table = wizard.table.trim().to_owned();
                    let path = wizard.path.trim().to_owned();
                    if table.is_empty() || path.is_empty() {
                        self.status_message = "copy wizard: table and path required".into();
                    } else if self.read_only && wizard.direction == CopyDirection::Import {
                        self.status_message = r"read-only: \copy import rejected".into();
                    } else {
                        self.pending_copy = Some(CopyRequest {
                            direction: wizard.direction,
                            format: wizard.format,
                            table,
                            path: path.clone(),
                            columns: wizard.columns.trim().to_owned(),
                        });
                        if wizard.direction == CopyDirection::Export {
                            self.remember_export_dir(&path);
                        }
                        self.copy_wizard = None;
                        self.status_message = "copy running".into();
                        self.toasts.show("copy running — Ctrl-c cancels", 20);
                    }
                }
                self.dirty = true;
            }
            Action::CopyWizardCancel => {
                self.copy_wizard = None;
                self.dirty = true;
            }
            Action::CancelCopy => {
                if self.copy_running {
                    self.pending_cancel_copy = true;
                    self.status_message = "cancelling copy".into();
                } else {
                    self.status_message = "no copy running".into();
                }
                self.dirty = true;
            }
            Action::SnippetManagerOpen => {
                self.open_snippet_manager();
                self.dirty = true;
            }
            Action::SnippetManagerMove(down) => {
                if let Some(manager) = self.snippet_manager.as_mut()
                    && manager.editing.is_none()
                {
                    let count = self.snippets.snippets.len();
                    if count > 0 {
                        manager.selected = if down {
                            (manager.selected + 1).min(count - 1)
                        } else {
                            manager.selected.saturating_sub(1)
                        };
                    }
                }
                self.dirty = true;
            }
            Action::SnippetManagerNew => {
                if let Some(manager) = self.snippet_manager.as_mut() {
                    manager.editing = Some(SnippetEdit {
                        original: None,
                        field: 0,
                        name: String::new(),
                        body: String::new(),
                        description: String::new(),
                    });
                }
                self.dirty = true;
            }
            Action::SnippetManagerEdit => {
                let selected = self
                    .snippet_manager
                    .as_ref()
                    .map(|manager| manager.selected)
                    .unwrap_or(0);
                let name = self.snippet_names().get(selected).cloned();
                if let Some(name) = name
                    && let Some(snippet) = self.snippets.get(&name).cloned()
                    && let Some(manager) = self.snippet_manager.as_mut()
                {
                    manager.editing = Some(SnippetEdit {
                        original: Some(name.clone()),
                        field: 0,
                        name,
                        body: snippet.body,
                        description: snippet.description,
                    });
                }
                self.dirty = true;
            }
            Action::SnippetManagerDelete => {
                if let Some(manager) = self.snippet_manager.as_ref()
                    && manager.editing.is_none()
                {
                    let names = self.snippet_names();
                    if let Some(name) = names.get(manager.selected).cloned() {
                        self.snippets.remove(&name);
                        if let Some(path) = &self.snippets_path
                            && let Err(error) = self.snippets.save_to_path(path)
                        {
                            self.status_message = format!("snippet delete failed: {error}");
                        } else {
                            self.status_message = format!("snippet removed: {name}");
                        }
                        if let Some(manager) = self.snippet_manager.as_mut() {
                            manager.selected = manager
                                .selected
                                .min(self.snippets.snippets.len().saturating_sub(1));
                        }
                    }
                }
                self.dirty = true;
            }
            Action::SnippetManagerField(down) => {
                if let Some(edit) = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.as_mut())
                {
                    edit.field = if down {
                        (edit.field + 1) % 3
                    } else {
                        (edit.field + 2) % 3
                    };
                }
                self.dirty = true;
            }
            Action::SnippetManagerChar(ch) => {
                if let Some(edit) = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.as_mut())
                    && !ch.is_control()
                {
                    match edit.field {
                        0 => edit.name.push(ch),
                        1 => edit.body.push(ch),
                        _ => edit.description.push(ch),
                    }
                }
                self.dirty = true;
            }
            Action::SnippetManagerBackspace => {
                if let Some(edit) = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.as_mut())
                {
                    match edit.field {
                        0 => {
                            edit.name.pop();
                        }
                        1 => {
                            edit.body.pop();
                        }
                        _ => {
                            edit.description.pop();
                        }
                    }
                }
                self.dirty = true;
            }
            Action::SnippetManagerSave => {
                let edit = self
                    .snippet_manager
                    .as_mut()
                    .and_then(|manager| manager.editing.take());
                if let Some(edit) = edit {
                    let result = self
                        .snippets
                        .upsert(&edit.name, &edit.body, &edit.description);
                    match result {
                        Ok(()) => {
                            if let Some(original) = edit.original.as_deref()
                                && original != edit.name.trim()
                            {
                                self.snippets.remove(original);
                            }
                            if let Some(path) = &self.snippets_path
                                && let Err(error) = self.snippets.save_to_path(path)
                            {
                                self.status_message = format!("snippet save failed: {error}");
                            } else {
                                self.status_message =
                                    format!("snippet saved: {}", edit.name.trim());
                            }
                            let names = self.snippet_names();
                            if let Some(manager) = self.snippet_manager.as_mut()
                                && let Some(index) =
                                    names.iter().position(|n| n == edit.name.trim())
                            {
                                manager.selected = index;
                            }
                        }
                        Err(error) => {
                            if let Some(manager) = self.snippet_manager.as_mut() {
                                manager.editing = Some(edit);
                            }
                            self.status_message = error;
                        }
                    }
                }
                self.dirty = true;
            }
            Action::SnippetManagerCancel => {
                let editing_was_open = self
                    .snippet_manager
                    .as_ref()
                    .is_some_and(|manager| manager.editing.is_some());
                if editing_was_open {
                    if let Some(manager) = self.snippet_manager.as_mut() {
                        manager.editing = None;
                    }
                } else {
                    self.snippet_manager = None;
                }
                self.dirty = true;
            }
            Action::KeymapEditorOpen => {
                self.keymap_editor = Some(KeymapEditorState {
                    selected: 0,
                    capturing: false,
                    captured: Vec::new(),
                    conflict: None,
                    message: "Enter rebind · x restore · r reset all · Esc close".into(),
                });
                self.dirty = true;
            }
            Action::KeymapEditorMove(down) => {
                let count = self.keymap_entries().len();
                if let Some(editor) = self.keymap_editor.as_mut()
                    && count > 0
                {
                    editor.selected = if down {
                        (editor.selected + 1).min(count - 1)
                    } else {
                        editor.selected.saturating_sub(1)
                    };
                }
                self.dirty = true;
            }
            Action::KeymapEditorCaptureStart => {
                if let Some(editor) = self.keymap_editor.as_mut() {
                    editor.capturing = true;
                    editor.captured.clear();
                    editor.conflict = None;
                    editor.message = "press new keys · Enter finish · Esc cancel".into();
                }
                self.dirty = true;
            }
            Action::KeymapEditorCaptureKey(key) => {
                let Some(editor_snapshot) = self.keymap_editor.as_ref() else {
                    self.dirty = true;
                    return;
                };
                if !editor_snapshot.capturing {
                    self.dirty = true;
                    return;
                }
                let selected = editor_snapshot.selected;
                if matches!(key, Key::Esc) {
                    if let Some(editor) = self.keymap_editor.as_mut() {
                        editor.capturing = false;
                        editor.captured.clear();
                        editor.message = "cancelled".into();
                    }
                } else if matches!(key, Key::Enter) && !editor_snapshot.captured.is_empty() {
                    let keys = editor_snapshot.captured.clone();
                    let entries = self.keymap_entries();
                    let target_scope = entries
                        .get(selected)
                        .map(|(id, _, _)| binding_scope(id))
                        .unwrap_or("editor");
                    let conflict = entries.iter().find(|(id, existing, _)| {
                        Some(id.as_str())
                            != entries.get(selected).map(|(target, _, _)| target.as_str())
                            && binding_scope(id) == target_scope
                            && (existing == &keys
                                || existing.starts_with(&keys)
                                || keys.starts_with(existing))
                    });
                    if let Some((conflict_id, other_keys, _)) = conflict {
                        let message = format!(
                            "conflict with {conflict_id} ({})",
                            other_keys
                                .iter()
                                .map(pgx_edit::keymap::key_label)
                                .collect::<Vec<_>>()
                                .join(" ")
                        );
                        if let Some(editor) = self.keymap_editor.as_mut() {
                            editor.conflict = Some(message);
                            editor.message = "conflict — press keys to retry".into();
                            editor.captured.clear();
                        }
                    } else if let Some((target_id, _, _)) = entries.get(selected).cloned() {
                        let tokens = keys
                            .iter()
                            .map(pgx_edit::keymap::key_to_config)
                            .collect::<Vec<_>>();
                        let label = keys
                            .iter()
                            .map(pgx_edit::keymap::key_label)
                            .collect::<Vec<_>>()
                            .join(" ");
                        self.keymap_overrides.insert(target_id.clone(), tokens);
                        self.rebuild_keymap();
                        self.persist_settings();
                        if let Some(editor) = self.keymap_editor.as_mut() {
                            editor.capturing = false;
                            editor.captured.clear();
                            editor.conflict = None;
                            editor.message = format!("bound {target_id} to {label}");
                        }
                    }
                } else if let Some(editor) = self.keymap_editor.as_mut()
                    && editor.captured.len() < 3
                {
                    editor.captured.push(key);
                }
                self.dirty = true;
            }
            Action::KeymapEditorClear => {
                let selected = self
                    .keymap_editor
                    .as_ref()
                    .map(|editor| editor.selected)
                    .unwrap_or(0);
                if let Some((id, _, _)) = self.keymap_entries().get(selected) {
                    let id = id.clone();
                    self.keymap_overrides.remove(&id);
                    self.rebuild_keymap();
                    self.persist_settings();
                    if let Some(editor) = self.keymap_editor.as_mut() {
                        editor.message = format!("restored default for {id}");
                        editor.conflict = None;
                    }
                }
                self.dirty = true;
            }
            Action::KeymapEditorReset => {
                self.keymap_overrides.clear();
                self.rebuild_keymap();
                self.persist_settings();
                if let Some(editor) = self.keymap_editor.as_mut() {
                    editor.message = "all keymap overrides reset".into();
                    editor.capturing = false;
                    editor.captured.clear();
                    editor.conflict = None;
                }
                self.dirty = true;
            }
            Action::KeymapEditorCancel => {
                self.keymap_editor = None;
                self.dirty = true;
            }
            Action::MacroManagerOpen => {
                self.macro_manager = Some(MacroManagerState::default());
                self.dirty = true;
            }
            Action::MacroManagerMove(down) => {
                if let Some(manager) = self.macro_manager.as_mut() {
                    let count = self.macros.macros.len();
                    if count > 0 {
                        manager.selected = if down {
                            (manager.selected + 1).min(count - 1)
                        } else {
                            manager.selected.saturating_sub(1)
                        };
                    }
                }
                self.dirty = true;
            }
            Action::MacroManagerPlay => {
                let selected = self
                    .macro_manager
                    .as_ref()
                    .map(|manager| manager.selected)
                    .unwrap_or(0);
                if let Some(name) = self.macro_names().get(selected).cloned() {
                    self.play_macro(&name);
                }
                self.dirty = true;
            }
            Action::MacroManagerDelete => {
                let selected = self
                    .macro_manager
                    .as_ref()
                    .map(|manager| manager.selected)
                    .unwrap_or(0);
                if let Some(name) = self.macro_names().get(selected).cloned() {
                    self.macros.remove(&name);
                    self.save_macros();
                    if let Some(manager) = self.macro_manager.as_mut() {
                        manager.selected = manager
                            .selected
                            .min(self.macros.macros.len().saturating_sub(1));
                    }
                    self.status_message = format!("macro removed: {name}");
                }
                self.dirty = true;
            }
            Action::MacroManagerRecordToggle => {
                if self.macro_recording.is_some() {
                    self.stop_macro_recording();
                } else {
                    self.mode = Mode::Command;
                    self.command = "macro record ".into();
                    self.macro_manager = None;
                    self.status_message = "macro record name".into();
                }
                self.dirty = true;
            }
            Action::MacroManagerCancel => {
                self.macro_manager = None;
                self.dirty = true;
            }
            Action::MacroStop => {
                self.stop_macro_recording();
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
            Action::HelpTab(tab) => {
                self.help_tab = tab;
                self.help_scroll = 0;
                self.help_filter.clear();
                self.help_searching = false;
                self.dirty = true;
            }
            Action::HelpNextTab(back) => {
                self.help_tab = if back {
                    self.help_tab.prev()
                } else {
                    self.help_tab.next()
                };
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
                self.reconnect_remaining = 0;
                self.pending_reconnect = true;
                self.status_message = "reconnecting".into();
                self.dirty = true;
            }
            Action::ReconnectTick => {
                if self.connection_lost && !self.pending_reconnect {
                    self.reconnect_remaining = self.reconnect_remaining.saturating_sub(1);
                    if self.reconnect_remaining == 0 {
                        self.connection_lost = false;
                        self.pending_reconnect = true;
                        self.status_message = "reconnecting".into();
                    }
                    self.dirty = true;
                }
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
                        Key::Backspace | Key::CtrlBackspace => true,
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
            Action::EditorScrollHorizontal(delta) => {
                if let Some(rects) = self.layout_rects() {
                    let inner_w = usize::from(rects.editor.width.saturating_sub(2)).max(1);
                    let gutter = pgx_ui::editor::gutter_width(self.editor.buffer.line_count());
                    let text_w = inner_w.saturating_sub(gutter).max(1);
                    let content_w = (0..self.editor.buffer.line_count())
                        .map(|line| self.editor.buffer.line_visual_width(line))
                        .max()
                        .unwrap_or(0);
                    let max_left = content_w.saturating_sub(text_w);
                    let next = self.editor.left_col as i32 + i32::from(delta);
                    self.editor.left_col = next.clamp(0, max_left as i32) as usize;
                }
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
            Action::Tick => {}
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
            self.save_current_session();
            self.persist_settings();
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

    /// Raw viewport height of the results body, without the grid header row.
    fn results_inner_height(&self) -> usize {
        let Some(rects) = self.layout_rects() else {
            return 18;
        };
        let border = if self.grid.border == 0 { 0 } else { 2 };
        usize::from(rects.results.height.saturating_sub(border)).max(1)
    }

    fn active_visible_rows(&self) -> Vec<usize> {
        self.first_set()
            .map(|set| pgx_ui::results::visible_row_indices(set, &self.grid).to_vec())
            .unwrap_or_default()
    }

    fn sync_combined_scroll(&mut self) {
        if self.results.len() <= 1 || self.grid.detail_mode {
            return;
        }
        let blocks = pgx_ui::results::combined_blocks(&self.results, &self.grid);
        let Some(block) = blocks.get(self.result_index).copied() else {
            return;
        };
        let set = &self.results[self.result_index];
        let line = if set.columns.is_empty() {
            block.start
        } else {
            let rows = pgx_ui::results::visible_row_indices(set, &self.grid);
            let position = rows
                .iter()
                .position(|row| *row == self.grid.row)
                .unwrap_or(0);
            (block.rows_start + position).min(block.start + block.height.saturating_sub(1))
        };
        let height = self.results_inner_height();
        let total = blocks.last().map_or(0, |block| block.start + block.height);
        let max_scroll = total.saturating_sub(height);
        let mut scroll = self.grid.combined_scroll.min(max_scroll);
        if line < scroll {
            scroll = line;
        } else if line >= scroll + height {
            scroll = line + 1 - height;
        }
        self.grid.combined_scroll = scroll.min(max_scroll);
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

    fn pager_visible_cols(&self) -> usize {
        let (cols, _) = self.term_size;
        if cols == 0 {
            80
        } else {
            usize::from(cols.saturating_sub(2)).max(1)
        }
    }

    fn clamp_tree(&mut self) {
        let height = self.tree_height();
        self.tree.clamp(height);
        if let Some(rects) = self.layout_rects() {
            let width = usize::from(rects.tree.width.saturating_sub(2)).max(1);
            self.tree.clamp_horizontal(width);
        }
    }

    fn clamp_help(&mut self) {
        let rows = pgx_ui::help::rows_with_global(&self.keymap, &self.global_keymap);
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
            let max_scroll = self.editor.buffer.line_count().saturating_sub(1);
            self.editor.scroll = self.editor.scroll.min(max_scroll);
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

    /// Notifications matching the MESSAGES inbox filter, newest first.
    pub fn notifications_filtered(&self) -> Vec<&NotifyMessage> {
        let needle = self.notify_filter.to_lowercase();
        self.notifications
            .iter()
            .rev()
            .filter(|message| {
                needle.is_empty()
                    || message.channel.to_lowercase().contains(&needle)
                    || message.payload.to_lowercase().contains(&needle)
            })
            .collect()
    }

    /// History entries for the History page: newest first, filtered to the
    /// active connection unless "all connections" scope is on (or no DB is
    /// connected), then by `history_query` over SQL + connection.
    pub fn history_filtered(&self) -> Vec<&HistoryEntry> {
        let scoped = !self.history_scope_all && self.connected;
        let needle = self.history_query.to_lowercase();
        let mut entries: Vec<&HistoryEntry> = self
            .history
            .entries()
            .iter()
            .rev()
            .filter(|entry| !scoped || entry.connection == self.connection_identity)
            .filter(|entry| {
                needle.is_empty()
                    || entry.sql.to_lowercase().contains(&needle)
                    || entry.connection.to_lowercase().contains(&needle)
            })
            .collect();
        entries.sort_by_key(|entry| !entry.pinned);
        entries
    }

    fn clamp_conn(&mut self) {
        let len = self.connections.len();
        self.conn_selected = if len == 0 {
            0
        } else {
            self.conn_selected.min(len - 1)
        };
    }

    fn rename_connection(&mut self, old: &str, new: &str) {
        let new = new.trim();
        if new.is_empty() {
            self.status_message = "usage: :conn rename [old] <new>".into();
            self.dirty = true;
            return;
        }
        if self.connections.get(old).is_none() {
            self.status_message = format!("no such connection: {old}");
            self.dirty = true;
            return;
        }
        if old != new && self.connections.get(new).is_some() {
            self.status_message = format!("connection already exists: {new}");
            self.dirty = true;
            return;
        }
        let Some(mut entry) = self.connections.get(old).cloned() else {
            return;
        };
        let old_name = entry.name.clone();
        entry.name = new.to_owned();
        if let Err(error) = SavedConnection::new(
            &entry.name,
            &entry.host,
            entry.port,
            &entry.user,
            entry.password.clone(),
            &entry.dbname,
            entry.sslmode,
        ) {
            self.status_message = format!("invalid connection: {error}");
            self.dirty = true;
            return;
        }
        self.connections.remove(&old_name);
        self.connections.upsert(entry);
        if let Some(index) = self
            .connections
            .entries()
            .iter()
            .position(|candidate| candidate.name == new)
        {
            self.conn_selected = index;
        }
        if self.last_connection.as_deref() == Some(old_name.as_str()) {
            self.last_connection = Some(new.to_owned());
        }
        match self.persist_connections() {
            Ok(()) => {
                self.status_message = format!("renamed {old_name} -> {new}");
                self.persist_settings();
            }
            Err(error) => self.status_message = format!("rename saved but write failed: {error}"),
        }
        self.dirty = true;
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
            6 => {
                self.grid.show_rownums = !self.grid.show_rownums;
                self.status_message = format!(
                    "row numbers: {}",
                    if self.grid.show_rownums { "on" } else { "off" }
                );
            }
            7 => {
                self.casual_editing = !self.casual_editing;
                self.editor.set_mode(EditorMode::Normal);
                self.status_message = format!(
                    "casual editing: {}",
                    if self.casual_editing { "on" } else { "off" }
                );
            }
            _ => {
                self.status_message = "h/l to adjust".into();
            }
        }
        if matches!(self.settings_selected, 0 | 3 | 4 | 5 | 6 | 7) {
            self.persist_settings();
        }
    }

    fn settings_config(&self) -> Config {
        Config {
            theme: self.theme_name.clone(),
            tree_width: self.layout.tree_width,
            editor_height: self.layout.editor_height,
            confirm_dangerous: self.confirm_dangerous,
            read_only: self.read_only,
            zebra: self.grid.zebra,
            row_numbers: self.grid.show_rownums,
            casual: self.casual_editing,
            last_connection: self.last_connection.clone(),
            column_widths: self.column_widths.clone(),
            custom_theme: self.custom_theme.clone(),
            sessions: self.sessions.clone(),
            recent_export_dirs: self.recent_export_dirs.clone(),
            recent_files: self.recent_files.clone(),
            keymap_overrides: self.keymap_overrides.clone(),
            syntax_hints: self.syntax_hints,
        }
    }

    fn persist_settings(&mut self) {
        let Some(path) = self.config_path.clone() else {
            return;
        };
        if let Err(error) = self.settings_config().save_to_path(&path) {
            self.status_message = format!("{} · config save failed: {error}", self.status_message);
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

    /// Queue clipboard text, update status, and surface a central toast.
    fn copy_out(&mut self, text: String, message: &str) {
        self.pending_clipboard = Some(text);
        self.status_message = message.to_owned();
        self.toasts.show(message, 15);
    }

    fn submit_snippet_prompt(&mut self) {
        let value = std::mem::take(&mut self.command);
        let Some(prompt) = self.snippet_prompt.as_mut() else {
            return;
        };
        let name = prompt.current_name().to_owned();
        prompt.values.push((name, value));
        prompt.index += 1;
        if prompt.index < prompt.names.len() {
            let next = prompt.current_name().to_owned();
            self.status_message = format!("fill {{{next}}}");
            return;
        }
        if let Some(prompt) = self.snippet_prompt.take() {
            let mut body = prompt.template;
            for (name, value) in prompt.values {
                body = body.replace(&format!("{{{name}}}"), &value);
            }
            self.mode = Mode::Normal;
            self.insert_text(&body);
            self.status_message = "snippet inserted".into();
        }
    }

    fn refresh_editor_search_status(&mut self) {
        if self.editor_search.is_empty() {
            self.status_message = format!(
                "{} · {}",
                if self.editor_search_replacing {
                    "replace"
                } else {
                    "search"
                },
                if self.editor_search_regex {
                    "regex on"
                } else {
                    "literal"
                }
            );
            return;
        }
        match self
            .editor
            .search_count(&self.editor_search, self.editor_search_regex)
        {
            Ok(count) => {
                self.status_message = format!(
                    "{count} matches · {} · {}",
                    if self.editor_search_replacing {
                        "replace"
                    } else {
                        "find"
                    },
                    if self.editor_search_regex {
                        "regex"
                    } else {
                        "literal"
                    }
                );
            }
            Err(error) => self.status_message = format!("bad regex: {error}"),
        }
    }

    /// Load persisted widths for the active result query, if any.
    fn apply_saved_widths(&mut self) {
        let Some(sql) = self.result_sql.clone() else {
            return;
        };
        let key = column_width_key(&sql);
        if let Some(saved) = self.column_widths.get(&key).cloned() {
            let columns = self.first_set().map_or(0, |set| set.columns.len());
            self.grid.widths = saved;
            self.grid.ensure_widths(columns);
        }
    }

    fn remember_grid_widths(&mut self) {
        let Some(sql) = self.result_sql.clone() else {
            return;
        };
        if self.grid.widths.is_empty() {
            return;
        }
        let key = column_width_key(&sql);
        self.column_widths.insert(key, self.grid.widths.clone());
        while self.column_widths.len() > 200 {
            if let Some(first) = self.column_widths.keys().next().cloned() {
                self.column_widths.remove(&first);
            } else {
                break;
            }
        }
        self.persist_settings();
    }

    fn open_column_picker(&mut self) {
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

    fn open_plans_picker(&mut self) {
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

    fn open_plan(&mut self, plan: &SavedPlan) {
        if plan.text.contains("cost=") {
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

    fn open_pinned_picker(&mut self) {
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

    fn open_themes_picker(&mut self) {
        let mut names = vec![
            "vscode",
            "petrol",
            "terminal",
            "nord",
            "tokyo",
            "catppuccin",
        ];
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

    fn open_recent_files_picker(&mut self) {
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

    fn open_startup_picker(&mut self) {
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

    fn pin_current_result(&mut self) {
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

    fn begin_data_edit(&mut self) {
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

    fn submit_data_edit_prompt(&mut self) {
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

    fn delete_selected_row(&mut self) {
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

    fn rollback_data_edits(&mut self) {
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

    fn commit_data_edits(&mut self) {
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

    fn compare_plans(&mut self) {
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

    fn compare_results(&mut self) {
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
            "current: {} rows × {} cols\npinned:  {} rows × {} cols ({})\n\n",
            current.rows.len(),
            current.columns.len(),
            previous.rows.len(),
            previous.columns.len(),
            pinned.name
        );
        if current.columns != previous.columns {
            text.push_str("columns differ:\n");
            text.push_str(&format!("  current: {}\n", current.columns.join(", ")));
            text.push_str(&format!("  pinned:  {}\n", previous.columns.join(", ")));
        }
        let common_rows = current.rows.len().min(previous.rows.len());
        let mut diffs = 0usize;
        for row in 0..common_rows {
            if current.rows[row] != previous.rows[row] {
                diffs += 1;
                if diffs <= 20 {
                    text.push_str(&format!("row {row}:\n"));
                    text.push_str(&format!("  - {}\n", format_row(&previous.rows[row])));
                    text.push_str(&format!("  + {}\n", format_row(&current.rows[row])));
                }
            }
        }
        if current.rows.len() != previous.rows.len() {
            text.push_str(&format!(
                "row count differs by {}\n",
                current.rows.len() as i64 - previous.rows.len() as i64
            ));
        }
        if diffs == 0
            && current.columns == previous.columns
            && current.rows.len() == previous.rows.len()
        {
            text.push_str("results are identical\n");
        } else {
            text.push_str(&format!("{diffs} differing rows (first 20 shown)\n"));
        }
        self.pager.open(&text);
        self.status_message = "result comparison".into();
        self.dirty = true;
    }

    fn show_lineage(&mut self) {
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

    fn theme_by_name(&self, name: &str) -> pgx_ui::theme::Theme {
        if name.eq_ignore_ascii_case("custom") {
            self.custom_theme.clone().unwrap_or_default()
        } else {
            pgx_ui::theme::Theme::builtin(name)
        }
    }

    /// Save the live editor into the active tab.
    fn sync_active_tab(&mut self) {
        let text = self.editor.buffer.text();
        let cursor = self.editor.selection.head();
        self.tabs.sync_active(&text, cursor);
    }

    /// Stash the active editor (with undo history) before switching tabs.
    fn save_active_editor(&mut self) {
        self.sync_active_tab();
        self.tab_editors.resize_with(self.tabs.len(), || None);
        let active = self.tabs.active;
        let editor = std::mem::replace(&mut self.editor, EditorState::new(""));
        if let Some(slot) = self.tab_editors.get_mut(active) {
            *slot = Some(editor);
        } else {
            self.editor = editor;
        }
    }

    /// Finalize a staged-edit commit after the DB reports success/failure.
    fn finish_data_edit_commit(&mut self, success: bool) -> Option<String> {
        if !self.data_edit_commit_running {
            return None;
        }
        self.data_edit_commit_running = false;
        if success {
            let count = self.data_edits.len();
            self.data_edits.clear();
            self.toasts.show("edits committed", 15);
            Some(format!("{count} edits committed"))
        } else {
            Some("edit commit failed — staged edits kept".into())
        }
    }

    /// Persist an EXPLAIN result's text as a saved plan.
    fn maybe_save_plan(&mut self) {
        let Some(sql) = self.result_sql.clone() else {
            return;
        };
        if !sql.trim_start().to_ascii_lowercase().starts_with("explain") {
            return;
        }
        let Some(set) = self.results.first() else {
            return;
        };
        let text = set
            .rows
            .iter()
            .filter_map(|row| row.first().cloned().flatten())
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            return;
        }
        self.saved_plans.push(SavedPlan {
            sql,
            at: now_secs(),
            text,
        });
        if self.saved_plans.len() > 50 {
            let drop = self.saved_plans.len() - 50;
            self.saved_plans.drain(0..drop);
        }
    }

    fn open_file(&mut self, path: &str) -> bool {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let show_whitespace = self.editor.show_whitespace;
                let wrap = self.editor.wrap;
                self.sync_active_tab();
                self.editor = EditorState::new(&text);
                self.editor.show_whitespace = show_whitespace;
                self.editor.wrap = wrap;
                self.editor.set_mode(EditorMode::Normal);
                let name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_owned();
                if let Some(tab) = self.tabs.tabs.get_mut(self.tabs.active) {
                    tab.name = name;
                    tab.path = Some(path.to_owned());
                    tab.text = text;
                    tab.cursor = 0;
                }
                self.status_message = format!("opened {path}");
                self.remember_recent_file(path);
                self.dirty = true;
                true
            }
            Err(error) => {
                self.status_message = format!("open failed: {error}");
                self.dirty = true;
                false
            }
        }
    }

    fn write_file(&mut self, path: Option<&str>) {
        let target = path
            .map(str::to_owned)
            .or_else(|| self.tabs.active_tab().and_then(|tab| tab.path.clone()));
        let Some(target) = target else {
            self.status_message = "no file path — use :write <path>".into();
            self.dirty = true;
            return;
        };
        let text = self.editor.buffer.text();
        match std::fs::write(&target, text) {
            Ok(()) => {
                let name = std::path::Path::new(&target)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&target)
                    .to_owned();
                self.sync_active_tab();
                if let Some(tab) = self.tabs.tabs.get_mut(self.tabs.active) {
                    tab.name = name;
                    tab.path = Some(target.clone());
                }
                self.status_message = format!("wrote {target}");
                self.remember_recent_file(&target);
            }
            Err(error) => self.status_message = format!("write failed: {error}"),
        }
        self.dirty = true;
    }

    fn run_file(&mut self, path: &str) {
        if self.open_file(path) {
            let confirm = self.pending_confirm.is_some();
            self.start_run(true, confirm);
        }
    }

    fn remember_recent_file(&mut self, path: &str) {
        let path = std::fs::canonicalize(path)
            .map(|full| full.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_owned());
        self.recent_files.retain(|existing| existing != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(12);
        self.persist_settings();
    }

    fn rename_tab(&mut self, name: &str) {
        if name.is_empty() {
            self.status_message = "usage: :rename <name>".into();
            self.dirty = true;
            return;
        }
        if let Some(tab) = self.tabs.tabs.get_mut(self.tabs.active) {
            tab.name = name.to_owned();
            self.status_message = format!("tab renamed: {name}");
        }
        self.dirty = true;
    }

    fn format_sql_buffer(&mut self) {
        let current = self.editor.buffer.text();
        let formatted = pgx_edit::format::format_sql(&current);
        if formatted == current {
            self.status_message = "already formatted".into();
            self.dirty = true;
            return;
        }
        self.editor.set_text(&formatted);
        self.sync_active_tab();
        self.status_message = "formatted SQL".into();
        self.dirty = true;
    }

    fn insert_row_command(&mut self, rest: &str) {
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
        let mut columns = Vec::new();
        let mut values = Vec::new();
        for pair in rest.split_whitespace() {
            let Some((column, value)) = pair.split_once('=') else {
                continue;
            };
            if column.is_empty() {
                continue;
            }
            columns.push(quote_identifier(column));
            values.push(sql_literal(value));
        }
        let sql = if columns.is_empty() {
            format!("INSERT INTO {} DEFAULT VALUES", quote_table_ref(&table))
        } else {
            format!(
                "INSERT INTO {} ({}) VALUES ({})",
                quote_table_ref(&table),
                columns.join(", "),
                values.join(", ")
            )
        };
        self.data_edits.push(DataEdit {
            sql,
            row: usize::MAX,
            col: 0,
            old: None,
            new: None,
            removed_row: None,
        });
        self.status_message = format!(
            "staged insert {} — :commit-edits applies · :rollback-edits cancels",
            self.data_edits.len()
        );
        self.dirty = true;
    }

    /// Record the last run into history (masked) and append to disk.
    fn record_history(
        &mut self,
        elapsed: std::time::Duration,
        success: bool,
        error: Option<String>,
        rows: Option<usize>,
    ) {
        let Some(request) = self.pending_history.take() else {
            return;
        };
        let sql = mask_secrets(&request.sql);
        let entry = HistoryEntry {
            sql,
            connection: self.connection_identity.clone(),
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            duration_ms: elapsed.as_millis() as u64,
            success,
            error: error.map(|message| mask_secrets(&message)),
            rows,
            pinned: false,
        };
        self.history.record(entry.clone());
        if let Some(path) = &self.history_path {
            History::append(path, &entry);
        }
    }

    /// Load the active tab's text and cursor into the editor, restoring the
    /// cached editor (undo history) when its content still matches the tab.
    fn load_active_tab(&mut self) {
        self.tab_editors.resize_with(self.tabs.len(), || None);
        let Some(tab) = self.tabs.active_tab() else {
            return;
        };
        let text = tab.text.clone();
        let cursor = tab.cursor;
        if let Some(cached) = self
            .tab_editors
            .get_mut(self.tabs.active)
            .and_then(Option::take)
            && cached.buffer.text() == text
        {
            self.editor = cached;
            return;
        }
        self.editor = EditorState::new(&text);
        let cursor = cursor.min(self.editor.buffer.len_chars());
        self.editor
            .set_selection(pgx_edit::selection::Selection::point(cursor));
    }

    /// Rebuild completion candidates from the catalog snapshot and the
    /// statement before the cursor. Runs in the reducer but is pure memory
    /// work over the cache; catalog refresh happens in background tasks.
    fn refresh_completion(&mut self) {
        let head = self.editor.selection.head();
        let before = self.editor.buffer.slice(0, head);
        let prefix = trailing_prefix(&before);
        let context = context::classify(&before);
        let (key, pool_key) = match &context {
            Context::SchemaQualified(base) => {
                let aliases = context::aliases(&before);
                if let Some((_, relation)) = aliases.iter().find(|(alias, _)| *alias == *base) {
                    let relation = normalize_relation(relation);
                    (format!("columns:{relation}"), Some(relation))
                } else {
                    (format!("schema:{base}"), None)
                }
            }
            Context::Relation => ("relation".to_owned(), None),
            Context::General => ("general".to_owned(), None),
        };

        if self.completion_key.as_deref() != Some(key.as_str()) {
            let mut candidates: Vec<pgx_ui::completion::Candidate> = Vec::new();
            match &context {
                Context::SchemaQualified(base) => {
                    // `base.`: columns when base is a statement alias, otherwise
                    // tables/views of that schema.
                    if let Some(relation) = pool_key {
                        candidates.extend(
                            self.catalog
                                .columns_of(&relation)
                                .into_iter()
                                .map(to_candidate),
                        );
                    } else {
                        candidates.extend(
                            self.catalog
                                .schema_items(base)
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
            self.completion_key = Some(key);
            self.completion.set_pool(candidates);
        }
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
        if self.pending_confirm.is_some() {
            return "dangerous statement · y/Enter run · n/Esc cancel";
        }
        if self.export_dialog.is_some() {
            return "export · Tab field · ←/→ value · Enter save · Esc cancel";
        }
        if self.copy_wizard.is_some() {
            return "copy wizard · Tab field · i/e direction · f format · Enter run · Esc cancel";
        }
        if let Some(manager) = &self.snippet_manager {
            return if manager.editing.is_some() {
                "snippet · Tab field · Enter save · Esc cancel"
            } else {
                "snippets · j/k select · Enter edit · n new · d delete · Esc close"
            };
        }
        if let Some(editor) = &self.keymap_editor {
            return if editor.capturing {
                "press new keys · Enter finish · Esc cancel"
            } else {
                "keymap · j/k move · Enter rebind · x restore · r reset · Esc close"
            };
        }
        if self.macro_manager.is_some() {
            return "macros · j/k select · Enter play · r record/stop · d delete · Esc close";
        }
        if self.connecting {
            return "connecting in background · Esc cancel";
        }
        if self.copy_running {
            return "copy running in background · Ctrl-c cancel";
        }
        if self.data_edit_prompt.is_some() {
            return "type value (empty = NULL) · Enter stage edit · Esc cancel";
        }
        if self.snippet_prompt.is_some() {
            return "type value · Enter next · Esc cancel";
        }
        if self.editor_searching {
            return "Enter search/replace · Tab replace field · Ctrl-r regex · Esc cancel";
        }
        if self.mode == Mode::Command {
            return "Enter submit · Esc cancel · Backspace edit";
        }
        if self.grid_searching {
            return "type to search · Enter jump · Esc cancel";
        }
        if self.notifications_filtering {
            return "type to filter notifications · Enter apply · Esc cancel";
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
            return "r run · R all · q query · t tree · d map · h history · c connections · s snippets · ? help";
        }
        if self.pane_prefix {
            return "choose pane: h tree · j results · k/l editor";
        }
        match self.page {
            Page::History => {
                "j/k move · Enter open · y copy · p pin · a scope · / filter · Esc back"
            }
            Page::Connections => {
                if let Some(form) = &self.conn_form {
                    if form.typing {
                        "type value · Enter done · Esc finish"
                    } else {
                        "j/k field · i/Enter edit/save · Esc cancel"
                    }
                } else {
                    "j/k move · Enter connect · n new · e edit · d delete · r reconnect · D dup · R rename · t test · y copy"
                }
            }
            Page::Settings => "j/k move · h/l adjust · Enter toggle · Esc back",
            Page::Schema => {
                if self.schema_map.filtering {
                    "type to filter · Enter apply · Esc cancel"
                } else {
                    "Tab select · hjkl pan · f fit · c scope · e labels · v layout · t tree · +/- zoom · 0 reset · / filter · Enter query · r refresh · Esc back"
                }
            }
            Page::Sql => {
                if self.focus == Pane::Results && self.panel_tab == PanelTab::Output {
                    return "/ filter · c clear · Esc results";
                }
                match self.focus {
                    Pane::Tree => {
                        "j/k move · l/h expand · ←/→ scroll · Enter detail · / filter · s select · r refresh"
                    }
                    Pane::Results => {
                        if self.grid.inspecting {
                            "Esc close inspector"
                        } else {
                            "hjkl/←→ move · Enter inspect · s sort · x expand · f freeze · F filter · r rows · y/Y copy · / search · z fold · [ ] switch"
                        }
                    }
                    Pane::Editor => {
                        if self.casual_editing {
                            if self.editor.mode == EditorMode::Insert {
                                "type to edit · Esc done · Ctrl-Space menu · Ctrl-x complete · Shift←→ scroll · Alt-Enter run"
                            } else {
                                "i / Enter edit · arrows/hjkl move · Shift←→ scroll · Space menu · Alt-Enter run"
                            }
                        } else if self.editor.mode == EditorMode::Insert {
                            "Esc normal · Tab/Ctrl-x complete · Shift←→ scroll · Enter newline"
                        } else {
                            "i insert · Alt-Enter run · Space menu · : command · / search · Shift←→ scroll · Ctrl-w pane"
                        }
                    }
                }
            }
        }
    }

    /// Status text after a run: row count, plus elapsed time when `\timing`
    /// is on (psql is silent about timing by default).
    fn run_status(&self, elapsed: std::time::Duration) -> String {
        let summary = match self.first_set() {
            Some(set) if set.columns.is_empty() && !set.command_tag.is_empty() => {
                set.command_tag.clone()
            }
            Some(set) => format!("{} rows", set.rows.len()),
            None => "0 rows".into(),
        };
        if self.vars.timing() {
            format!("{summary} · {} ms", elapsed.as_millis())
        } else {
            summary
        }
    }

    /// Guess the table name from the query that produced the active result set.
    fn clipboard_table_name(&self) -> String {
        let Some(sql) = self.result_sql.as_deref() else {
            return "result".into();
        };
        let lower = sql.to_lowercase();
        let Some(index) = lower.rfind(" from ") else {
            return "result".into();
        };
        let rest = &sql[index + 6..];
        let name = rest
            .split_whitespace()
            .next()
            .unwrap_or("result")
            .trim_matches(|ch: char| ch == ';' || ch == ',' || ch == '(');
        if name.is_empty() {
            "result".into()
        } else {
            name.to_owned()
        }
    }

    fn clamp_grid(&mut self) {
        let rows = self.first_set().map_or(0, |set| set.rows.len());
        let columns = self.first_set().map_or(0, |set| set.columns.len());
        self.grid.row_digits = pgx_ui::results::row_digits(rows);
        if self.grid.detail_mode {
            self.grid.ensure_widths(columns);
            self.grid.row = self.grid.row.min(rows.saturating_sub(1));
            self.grid.normalize_col(columns);
            self.grid.top = self.grid.row;
            return;
        }
        if self.results.len() > 1 {
            self.grid.ensure_widths(columns);
            self.grid.row = self.grid.row.min(rows.saturating_sub(1));
            self.grid.normalize_col(columns);
            if self.grid.filter_only
                && !self.grid.query.trim().is_empty()
                && let Some(set) = self.first_set()
            {
                let indices = pgx_ui::results::visible_row_indices(set, &self.grid);
                if let Some(&first) = indices.first()
                    && !indices.contains(&self.grid.row)
                {
                    self.grid.row = first;
                }
            }
            let total = pgx_ui::results::combined_line_count(&self.results, &self.grid);
            let height = self.results_inner_height();
            self.grid.combined_scroll = self.grid.combined_scroll.min(total.saturating_sub(height));
            return;
        }
        self.grid.clamp(rows, columns, self.grid_clamp_height());
        if self.grid.filter_only
            && !self.grid.query.trim().is_empty()
            && let Some(set) = self.first_set()
        {
            let indices = pgx_ui::results::visible_row_indices(set, &self.grid);
            if let Some(&first) = indices.first()
                && !indices.contains(&self.grid.row)
            {
                self.grid.row = first;
                self.grid.clamp(rows, columns, self.grid_clamp_height());
            }
        }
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
            self.status_message = "dangerous statement — confirm in dialog (y/n)".into();
            self.dirty = true;
            return;
        }
        self.launch_request(request);
    }

    /// Open the export format/path dialog with a default path.
    fn open_export_dialog(&mut self, format: pgx_db::export::Format) {
        if self.first_set().is_none() {
            self.status_message = "nothing to export".into();
            return;
        }
        let filename = format!("export.{}", format.extension());
        let path = self
            .recent_export_dirs
            .last()
            .map(|dir| format!("{}/{}", dir.trim_end_matches('/'), filename))
            .unwrap_or(filename);
        self.export_dialog = Some(ExportDialog {
            format,
            path,
            field: 1,
            recent_selected: self.recent_export_dirs.len().saturating_sub(1),
        });
        self.status_message = "export: Tab field · ←/→ value · Enter save · Esc cancel".into();
        self.dirty = true;
    }

    fn remember_export_dir(&mut self, path: &str) {
        let dir = std::path::Path::new(path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(|parent| parent.to_string_lossy().into_owned())
            .unwrap_or_else(|| ".".into());
        self.recent_export_dirs.retain(|existing| existing != &dir);
        self.recent_export_dirs.push(dir);
        while self.recent_export_dirs.len() > 10 {
            self.recent_export_dirs.remove(0);
        }
        self.persist_settings();
    }

    fn open_copy_wizard(&mut self) {
        let path = self
            .recent_export_dirs
            .last()
            .map(|dir| format!("{}/export.csv", dir.trim_end_matches('/')))
            .unwrap_or_else(|| "export.csv".into());
        self.copy_wizard = Some(CopyWizardState {
            direction: CopyDirection::Import,
            format: pgx_db::export::Format::Csv,
            table: String::new(),
            path,
            columns: String::new(),
            field: 0,
            preview: Vec::new(),
        });
        self.refresh_copy_preview();
        self.status_message =
            "copy wizard: Tab field · i/e direction · f format · Enter run · Esc cancel".into();
        self.dirty = true;
    }

    fn refresh_copy_preview(&mut self) {
        let Some(wizard) = self.copy_wizard.as_mut() else {
            return;
        };
        let mut preview = Vec::new();
        match wizard.direction {
            CopyDirection::Import => {
                let delimiter = if wizard.format == pgx_db::export::Format::Tsv {
                    '\t'
                } else {
                    ','
                };
                if wizard.path.trim().is_empty() {
                    preview.push("path required to preview mapping".into());
                } else {
                    match std::fs::File::open(wizard.path.trim()) {
                        Ok(file) => {
                            use std::io::Read;
                            let mut text = String::new();
                            let _ = file.take(4096).read_to_string(&mut text);
                            let lines: Vec<&str> = text.lines().take(4).collect();
                            if let Some(header) = lines.first() {
                                let columns: Vec<String> = header
                                    .split(delimiter)
                                    .map(|col| col.trim().trim_matches('"').to_owned())
                                    .collect();
                                let mapping = if wizard.columns.trim().is_empty() {
                                    format!("{} → table columns (auto)", columns.join(", "))
                                } else {
                                    wizard.columns.clone()
                                };
                                preview.push(format!("mapping: {mapping}"));
                                preview.push(format!(
                                    "file columns ({}): {}",
                                    columns.len(),
                                    columns.join(", ")
                                ));
                                for row in lines.iter().skip(1) {
                                    preview.push(format!(
                                        "row: {}",
                                        row.chars().take(48).collect::<String>()
                                    ));
                                }
                            } else {
                                preview.push("file is empty".into());
                            }
                        }
                        Err(error) => preview.push(format!("cannot read file: {error}")),
                    }
                }
            }
            CopyDirection::Export => {
                let table = normalize_relation(wizard.table.trim());
                let columns = if table.is_empty() {
                    Vec::new()
                } else {
                    self.catalog.columns_of(&table)
                };
                if columns.is_empty() {
                    preview.push("select a table to preview columns".into());
                } else {
                    preview.push(format!(
                        "columns ({}): {}",
                        columns.len(),
                        columns
                            .iter()
                            .map(|column| column.label.clone())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                preview.push(format!(
                    "export: {} as {} to {}",
                    if wizard.table.trim().is_empty() {
                        "table"
                    } else {
                        wizard.table.trim()
                    },
                    wizard.format.label(),
                    wizard.path
                ));
            }
        }
        if self.read_only && wizard.direction == CopyDirection::Import {
            preview.push("read-only: import disabled".into());
        }
        wizard.preview = preview;
    }

    fn open_snippet_manager(&mut self) {
        self.snippet_manager = Some(SnippetManagerState {
            selected: 0,
            editing: None,
        });
        self.status_message = "snippets: Enter edit · n new · d delete · Esc close".into();
        self.dirty = true;
    }

    pub fn snippet_names(&self) -> Vec<String> {
        self.snippets.snippets.keys().cloned().collect()
    }

    pub fn keymap_entries(&self) -> Vec<(String, Vec<Key>, Option<pgx_edit::command::Command>)> {
        let mut entries: Vec<_> = self
            .keymap
            .all_bindings()
            .into_iter()
            .map(|(keys, command)| (pgx_edit::keymap::command_id(&command), keys, Some(command)))
            .collect();
        entries.extend(
            self.global_keymap
                .bindings()
                .into_iter()
                .map(|(id, keys)| (id, keys, None)),
        );
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    }

    pub fn rebuild_keymap(&mut self) {
        let overrides: Vec<(String, Vec<Key>)> = self
            .keymap_overrides
            .iter()
            .filter_map(|(id, tokens)| {
                let keys: Option<Vec<Key>> = tokens
                    .iter()
                    .map(|token| pgx_edit::keymap::key_from_config(token))
                    .collect();
                keys.filter(|keys| !keys.is_empty())
                    .map(|keys| (id.clone(), keys))
            })
            .collect();
        self.keymap = Keymap::with_overrides(&overrides);
        self.global_keymap = GlobalKeymap::new(&overrides);
    }

    pub fn macro_names(&self) -> Vec<String> {
        self.macros.names()
    }

    fn save_macros(&mut self) {
        if let Some(path) = &self.macros_path
            && let Err(error) = self.macros.save_to_path(path)
        {
            self.status_message = format!("macro save failed: {error}");
        }
    }

    fn stop_macro_recording(&mut self) {
        if let Some(recording) = self.macro_recording.take() {
            if recording.body.trim().is_empty() {
                self.status_message = format!("macro {} empty — not saved", recording.name);
            } else {
                match self
                    .macros
                    .upsert(&recording.name, &recording.body, "recorded macro")
                {
                    Ok(()) => {
                        self.status_message = format!(
                            "macro saved: {} ({} bytes)",
                            recording.name,
                            recording.body.len()
                        );
                        self.save_macros();
                    }
                    Err(error) => self.status_message = error,
                }
            }
        } else {
            self.status_message = "not recording a macro".into();
        }
    }

    fn play_macro(&mut self, name: &str) {
        let Some(macro_body) = self.macros.get(name).map(|entry| entry.body.clone()) else {
            self.status_message = format!("no such macro: {name}");
            return;
        };
        self.macro_manager = None;
        self.editor = EditorState::new(&macro_body);
        self.sync_active_tab();
        self.completion.close();
        self.page = Page::Sql;
        self.focus = Pane::Editor;
        self.start_run(true, false);
        if self.pending_confirm.is_some() {
            self.status_message = format!("macro {name}: dangerous statement — confirm with y");
        } else if self.running {
            self.status_message = format!("playing macro: {name}");
        }
        self.dirty = true;
    }

    /// Execute a guard-checked request; records into an active macro.
    fn launch_request(&mut self, request: RunRequest) {
        if let Some(recording) = self.macro_recording.as_mut() {
            if !recording.body.is_empty() {
                recording.body.push('\n');
            }
            recording.body.push_str(&request.sql);
        }
        self.pending_history = Some(request.clone());
        self.pending_run = Some(request);
        self.running = true;
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.status_message = "running".into();
        self.dirty = true;
    }

    /// Capture the current tabs/layout/history position for session restore.
    fn save_current_session(&mut self) {
        if !self.connected || self.connection_identity == "not connected" {
            return;
        }
        self.sync_active_tab();
        let tabs = self
            .tabs
            .tabs
            .iter()
            .map(|tab| SessionTab {
                name: tab.name.clone(),
                text: tab.text.clone(),
                cursor: tab.cursor,
                path: tab.path.clone(),
            })
            .collect();
        self.sessions.insert(
            self.connection_identity.clone(),
            SessionSnapshot {
                tabs,
                active_tab: self.tabs.active,
                tree_width: Some(self.layout.tree_width),
                editor_height: Some(self.layout.editor_height),
                last_query: self.last_sql.clone(),
                history_selected: self.history_selected,
                history_top: self.history_top,
            },
        );
    }

    fn restore_session(&mut self, snapshot: &SessionSnapshot) {
        if !snapshot.tabs.is_empty() {
            self.tab_editors.clear();
            self.tabs = pgx_ui::tabs::TabsState {
                tabs: snapshot
                    .tabs
                    .iter()
                    .map(|tab| pgx_ui::tabs::BufferTab {
                        name: tab.name.clone(),
                        text: tab.text.clone(),
                        cursor: tab.cursor,
                        path: tab.path.clone(),
                    })
                    .collect(),
                active: snapshot.active_tab.min(snapshot.tabs.len() - 1),
            };
            self.load_active_tab();
        }
        if let Some(width) = snapshot.tree_width {
            self.layout.tree_width = width.clamp(
                pgx_ui::layout::TREE_WIDTH_MIN,
                pgx_ui::layout::TREE_WIDTH_MAX,
            );
        }
        if let Some(width) = snapshot.editor_height {
            self.layout.editor_height = width.clamp(
                pgx_ui::layout::EDITOR_HEIGHT_MIN,
                pgx_ui::layout::EDITOR_HEIGHT_MAX,
            );
        }
        self.last_sql = snapshot.last_query.clone();
        self.history_selected = snapshot.history_selected;
        self.history_top = snapshot.history_top;
        self.clamp_history();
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
                            "theme: {} (built-in: vscode, petrol, terminal, nord, tokyo, catppuccin; :themes for gallery)",
                            self.theme_name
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
                        self.status_message = "expanded: on".into();
                    }
                    ("expand" | "expanded", "off" | "false" | "0") => {
                        self.grid.expanded = false;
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
                    if let Some(snapshot) = self.sessions.get(&identity).cloned() {
                        self.restore_session(&snapshot);
                        self.status_message = "connected · session restored".into();
                    }
                }
            }
            DbEvent::Results {
                sets,
                elapsed,
                txn,
                sql,
            } => {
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
                self.grid.expanded = false;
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
                self.finish_data_edit_commit(false);
                self.status_message = "cancelled".into();
                self.running = false;
            }
            DbEvent::Disconnected => {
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
                for node in nodes {
                    self.tree_nodes.insert(node.id.clone(), node);
                }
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
        self.completion_key = None;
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
        // Editor search/replace prompt (started by / in normal mode).
        if self.editor_searching {
            match key {
                Key::Ctrl('r') => {
                    self.editor_search_regex = !self.editor_search_regex;
                    self.refresh_editor_search_status();
                }
                Key::Tab => {
                    self.editor_search_replacing = !self.editor_search_replacing;
                    if self.editor_search_replacing {
                        self.status_message = format!(
                            "replace with: {}",
                            if self.editor_search_replacement.is_empty() {
                                "(empty)"
                            } else {
                                &self.editor_search_replacement
                            }
                        );
                    } else {
                        self.refresh_editor_search_status();
                    }
                }
                Key::Char(ch) => {
                    if self.editor_search_replacing {
                        self.editor_search_replacement.push(ch);
                    } else {
                        self.editor_search.push(ch);
                    }
                    self.refresh_editor_search_status();
                }
                Key::Backspace => {
                    if self.editor_search_replacing {
                        self.editor_search_replacement.pop();
                    } else {
                        self.editor_search.pop();
                    }
                    self.refresh_editor_search_status();
                }
                Key::Enter => {
                    if self.editor_search_replacing {
                        match self.editor.replace_all(
                            &self.editor_search,
                            &self.editor_search_replacement,
                            self.editor_search_regex,
                        ) {
                            Ok(count) if count > 0 => {
                                self.status_message = format!("replaced {count} matches");
                            }
                            Ok(_) => self.status_message = "no matches".into(),
                            Err(error) => self.status_message = format!("bad regex: {error}"),
                        }
                    } else {
                        match self.editor.search_with(
                            &self.editor_search,
                            true,
                            self.editor_search_regex,
                        ) {
                            Ok(count) if count > 0 => {
                                self.status_message =
                                    format!("{count} matches · found: {}", self.editor_search);
                            }
                            Ok(_) => self.status_message = "no matches".into(),
                            Err(error) => self.status_message = format!("bad regex: {error}"),
                        }
                    }
                    self.editor_searching = false;
                    self.editor_search_replacing = false;
                }
                Key::Esc => {
                    self.editor_searching = false;
                    self.editor_search_replacing = false;
                    self.editor_search_regex = false;
                    self.editor_search.clear();
                    self.editor_search_replacement.clear();
                }
                _ => {}
            }
            self.dirty = true;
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
                Key::CtrlBackspace => {
                    command::apply(&mut self.editor, Command::DeleteWordBackward);
                }
                Key::CtrlDelete => {
                    command::apply(&mut self.editor, Command::DeleteWordForward);
                }
                Key::Ctrl('k') => {
                    command::apply(&mut self.editor, Command::DeleteLine);
                }
                Key::Ctrl('l') => {
                    command::apply(&mut self.editor, Command::ClearEditor);
                }
                Key::Left => command::apply(&mut self.editor, Command::Motion(Motion::Left)),
                Key::Right => command::apply(&mut self.editor, Command::Motion(Motion::Right)),
                Key::Up => command::apply(&mut self.editor, Command::Motion(Motion::Up)),
                Key::Down => command::apply(&mut self.editor, Command::Motion(Motion::Down)),
                Key::Home => command::apply(&mut self.editor, Command::Motion(Motion::LineStart)),
                Key::End => command::apply(&mut self.editor, Command::Motion(Motion::LineEnd)),
                Key::Ctrl('a') => {
                    command::apply(&mut self.editor, Command::Motion(Motion::LineStart));
                }
                Key::Ctrl('e') => {
                    command::apply(&mut self.editor, Command::Motion(Motion::LineEnd));
                }
                Key::Esc => {
                    if self.casual_editing {
                        let head = self.editor.selection.head();
                        self.editor
                            .set_selection(pgx_edit::selection::Selection::point(head));
                    }
                    self.editor.set_mode(EditorMode::Normal);
                }
                _ => {}
            }
            self.dirty = true;
            return;
        }

        // Casual idle mode: Enter is the edit hotkey beside `i`/`a`/`o`.
        if self.casual_editing && matches!(key, Key::Enter) {
            command::apply(&mut self.editor, Command::InsertBefore);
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
                self.editor_search_regex = false;
                self.editor_search_replacing = false;
                self.editor_search_replacement.clear();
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

/// Unique `{name}` placeholders in a snippet body, in first-seen order.
fn snippet_placeholders(template: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            break;
        };
        let name = &after[..end];
        if !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            && !names.iter().any(|existing| existing == name)
        {
            names.push(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    names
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

/// Result set that renders an error message in the last (`error`) column so
/// it can be selected and copied like any other grid cell.
fn error_result_set(message: &str, elapsed: std::time::Duration) -> ResultSet {
    let mut set = ResultSet::new("error".into(), elapsed);
    set.columns = vec!["kind".into(), "error".into()];
    let lines: Vec<&str> = if message.is_empty() {
        vec!["(empty error)"]
    } else {
        message.lines().collect()
    };
    for line in lines {
        set.rows
            .push(vec![Some("ERROR".into()), Some(line.to_owned())]);
    }
    if let Some(hint) = pgx_db::error::suggestion(message) {
        set.rows.push(vec![Some("HINT".into()), Some(hint)]);
    }
    set
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn quote_table_ref(table: &str) -> String {
    table
        .split('.')
        .map(|part| quote_identifier(part.trim().trim_matches('"')))
        .collect::<Vec<_>>()
        .join(".")
}

fn sql_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn format_row(row: &[Option<String>]) -> String {
    row.iter()
        .map(|cell| cell.clone().unwrap_or_else(|| "NULL".into()))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Stable FNV-1a hash of normalized SQL for persisted column widths.
fn column_width_key(sql: &str) -> String {
    let normalized = sql
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in normalized.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn compare_plan_text(before: &SavedPlan, after: &SavedPlan) -> String {
    let before_lines: Vec<&str> = before.text.lines().collect();
    let after_lines: Vec<&str> = after.text.lines().collect();
    let mut remaining: HashMap<&str, usize> = HashMap::new();
    for line in &after_lines {
        *remaining.entry(line).or_insert(0) += 1;
    }
    let mut removed = Vec::new();
    for line in &before_lines {
        if let Some(count) = remaining.get_mut(line)
            && *count > 0
        {
            *count -= 1;
        } else {
            removed.push(*line);
        }
    }
    let mut added_remaining: HashMap<&str, usize> = HashMap::new();
    for line in &before_lines {
        *added_remaining.entry(line).or_insert(0) += 1;
    }
    let mut added = Vec::new();
    for line in &after_lines {
        if let Some(count) = added_remaining.get_mut(line)
            && *count > 0
        {
            *count -= 1;
        } else {
            added.push(*line);
        }
    }
    let mut out = format!(
        "EXPLAIN comparison\nbefore: {} ({} lines)\nafter:  {} ({} lines)\n\n",
        before.sql.chars().take(70).collect::<String>(),
        before_lines.len(),
        after.sql.chars().take(70).collect::<String>(),
        after_lines.len()
    );
    out.push_str(&format!(
        "removed {} lines, added {} lines\n\n",
        removed.len(),
        added.len()
    ));
    for line in removed.iter().take(40) {
        out.push_str(&format!("- {line}\n"));
    }
    for line in added.iter().take(40) {
        out.push_str(&format!("+ {line}\n"));
    }
    out
}

fn lineage_of(sql: &str) -> (Vec<String>, Vec<String>) {
    const KEYWORDS: &[&str] = &[
        "select",
        "distinct",
        "from",
        "where",
        "join",
        "left",
        "right",
        "inner",
        "outer",
        "on",
        "group",
        "by",
        "order",
        "having",
        "limit",
        "offset",
        "as",
        "and",
        "or",
        "not",
        "null",
        "case",
        "when",
        "then",
        "else",
        "end",
        "with",
        "insert",
        "into",
        "values",
        "update",
        "set",
        "delete",
        "returning",
        "union",
        "all",
        "only",
    ];
    let mut tables: Vec<String> = Vec::new();
    let mut columns: Vec<String> = Vec::new();
    let push_unique = |list: &mut Vec<String>, value: String| {
        if !value.is_empty() && !list.contains(&value) {
            list.push(value);
        }
    };
    for statement in splitter::split(sql) {
        let tokens: Vec<String> = statement
            .sql
            .split(|ch: char| {
                ch.is_whitespace() || matches!(ch, ',' | ';' | '(' | ')' | '=' | '<' | '>')
            })
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .collect();
        let lowers: Vec<String> = tokens.iter().map(|token| token.to_lowercase()).collect();
        for (index, lower) in lowers.iter().enumerate() {
            if matches!(lower.as_str(), "from" | "join" | "update" | "into")
                && let Some(next) = tokens.get(index + 1)
            {
                let mut candidate = next.trim_matches(|ch: char| {
                    matches!(ch, '"' | '\'' | ';' | ',' | ':' | '[' | ']')
                });
                if candidate.eq_ignore_ascii_case("only")
                    && let Some(after) = tokens.get(index + 2)
                {
                    candidate = after.trim_matches(|ch: char| {
                        matches!(ch, '"' | '\'' | ';' | ',' | ':' | '[' | ']')
                    });
                }
                if !candidate.is_empty() && !KEYWORDS.contains(&candidate.to_lowercase().as_str()) {
                    push_unique(&mut tables, candidate.to_owned());
                }
            }
        }
        if let Some(select_pos) = lowers.iter().position(|token| token == "select")
            && let Some(from_pos) = lowers
                .iter()
                .enumerate()
                .skip(select_pos + 1)
                .find(|(_, t)| t.as_str() == "from")
                .map(|(i, _)| i)
        {
            for token in tokens.iter().take(from_pos).skip(select_pos + 1) {
                let lower = token.to_lowercase();
                if KEYWORDS.contains(&lower.as_str()) {
                    continue;
                }
                let cleaned =
                    token.trim_matches(|ch: char| matches!(ch, '"' | '\'' | ';' | ',' | ':'));
                if (cleaned.contains('.')
                    || cleaned
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_alphabetic() || ch == '_'))
                    && !cleaned.chars().all(|ch| ch.is_ascii_digit())
                {
                    push_unique(&mut columns, cleaned.to_owned());
                }
            }
        }
    }
    (tables, columns)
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
    use super::{Action, AppState, Mode, PickerMode};
    use pgx_db::config::SslMode;
    use pgx_db::connections::SavedConnection;
    use pgx_db::exec::DbEvent;
    use pgx_db::result::ResultSet;
    use pgx_ui::layout::Pane;
    use pgx_ui::pages::{
        CONN_NAME, CONN_PASSWORD, CONN_PORT, CONN_SSL, CONN_URL, CONN_USER, Page, PanelTab,
    };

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
        state.reduce(Action::GridToggleCollapse);
        assert!(state.grid.collapsed_sets.contains(&0));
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
            error: None,
            rows: None,
            pinned: false,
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
    fn settings_changes_persist_to_config_file() {
        let dir = std::env::temp_dir().join(format!(
            "pgx-settings-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = dir.join("pgx").join("config.toml");
        let mut state = AppState {
            config_path: Some(path.clone()),
            ..AppState::default()
        };
        state.settings_selected = 0;
        state.reduce(Action::SettingsToggle);
        state.settings_selected = 1;
        state.reduce(Action::SettingsAdjust(2));
        state.settings_selected = 3;
        state.reduce(Action::SettingsToggle);
        state.settings_selected = 4;
        state.reduce(Action::SettingsToggle);
        state.settings_selected = 5;
        state.reduce(Action::SettingsToggle);
        state.settings_selected = 6;
        state.reduce(Action::SettingsToggle);
        state.settings_selected = 7;
        state.reduce(Action::SettingsToggle);
        state.reduce(Action::SetTheme("nord".into()));

        let saved = crate::config::Config::load_from_path(&path);
        assert_eq!(saved.theme, "nord");
        assert_eq!(saved.tree_width, state.layout.tree_width);
        assert_eq!(saved.editor_height, state.layout.editor_height);
        assert_eq!(saved.confirm_dangerous, state.confirm_dangerous);
        assert_eq!(saved.read_only, state.read_only);
        assert_eq!(saved.zebra, state.grid.zebra);
        assert_eq!(saved.row_numbers, state.grid.show_rownums);
        assert_eq!(saved.casual, state.casual_editing);
        let _ = std::fs::remove_dir_all(&dir);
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
    fn snippet_placeholders_prompt_and_substitute() {
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new(""),
            ..AppState::default()
        };
        let mut snippets = pgx_db::snippets::Snippets::default();
        snippets.snippets.insert(
            "lookup".into(),
            pgx_db::snippets::Snippet {
                body: "select * from {schema}.{table} where id = {table}.id".into(),
                description: "lookup".into(),
            },
        );
        state.snippets = snippets;
        state.reduce(Action::PickerOpenSnippets);
        state.reduce(Action::PickerAccept);
        assert_eq!(state.mode, Mode::Command);
        assert_eq!(state.editor.buffer.text(), "");
        assert_eq!(
            state.snippet_prompt.as_ref().map(|p| p.current_name()),
            Some("schema")
        );
        assert!(state.status_message.contains("{schema}"));
        assert!(state.context_hints().contains("Enter next"));

        for ch in "public".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert_eq!(state.mode, Mode::Command);
        assert_eq!(state.command, "");
        assert_eq!(
            state.snippet_prompt.as_ref().map(|p| p.current_name()),
            Some("table")
        );
        assert!(state.status_message.contains("{table}"));

        for ch in "users".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.snippet_prompt.is_none());
        assert_eq!(
            state.editor.buffer.text(),
            "select * from public.users where id = users.id"
        );
    }

    #[test]
    fn snippet_placeholder_prompt_cancels_without_inserting() {
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new(""),
            ..AppState::default()
        };
        let mut snippets = pgx_db::snippets::Snippets::default();
        snippets.snippets.insert(
            "count".into(),
            pgx_db::snippets::Snippet {
                body: "select count(*) from {table}".into(),
                description: "row count".into(),
            },
        );
        state.snippets = snippets;
        state.reduce(Action::PickerOpenSnippets);
        state.reduce(Action::PickerAccept);
        assert_eq!(state.mode, Mode::Command);
        state.reduce(Action::CommandInsert('x'));
        state.reduce(Action::SetMode(Mode::Normal));
        assert_eq!(state.mode, Mode::Normal);
        assert!(state.snippet_prompt.is_none());
        assert!(state.command.is_empty());
        assert_eq!(state.editor.buffer.text(), "");
    }

    #[test]
    fn copy_actions_emit_toasts_and_update_clipboard() {
        let mut state = AppState::default();
        let mut set = pgx_db::result::ResultSet::new("select".into(), std::time::Duration::ZERO);
        set.columns = vec!["a".into(), "b".into()];
        set.rows = vec![vec![Some("1".into()), Some("x".into())]];
        state.results = vec![set];
        state.reduce(Action::GridCopyCell);
        assert_eq!(state.status_message, "cell copied");
        assert_eq!(state.pending_clipboard.as_deref(), Some("1"));
        assert_eq!(state.toasts.text(), Some("cell copied"));
        state.pending_clipboard = None;
        state.reduce(Action::GridCopyRow);
        assert_eq!(state.pending_clipboard.as_deref(), Some("1,x"));
        assert_eq!(state.toasts.text(), Some("row copied"));
        state.pending_clipboard = None;
        state.reduce(Action::GridCopyFormat(pgx_db::export::Format::Csv));
        assert!(
            state
                .toasts
                .text()
                .is_some_and(|text| text.starts_with("copied as"))
        );
        state.pending_clipboard = None;
        state.history.record(pgx_db::history::HistoryEntry {
            sql: "select 1".into(),
            connection: "dev".into(),
            at: 1,
            duration_ms: 1,
            success: true,
            error: None,
            rows: None,
            pinned: false,
        });
        state.reduce(Action::HistoryCopy);
        assert_eq!(state.pending_clipboard.as_deref(), Some("select 1"));
        assert_eq!(state.toasts.text(), Some("copied SQL"));
    }

    #[test]
    fn schema_ddl_invalidates_catalog_and_requests_refresh() {
        let mut state = completion_state("select * from ", vec![table("public", "users")]);
        state.completion.open = true;
        assert!(!state.catalog.is_empty());
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: Vec::new(),
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            sql: Some("drop table public.users;".into()),
        }));
        assert!(state.pending_catalog_refresh);
        assert!(state.catalog.is_empty());
        assert!(!state.completion.open);

        let mut state = completion_state("select * from ", vec![table("public", "users")]);
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: Vec::new(),
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            sql: Some("select * from public.users".into()),
        }));
        assert!(!state.pending_catalog_refresh);
        assert!(!state.catalog.is_empty());

        let mut state = completion_state("", vec![table("public", "users")]);
        state.reduce(Action::DbEvent(DbEvent::BatchDone {
            sets: Vec::new(),
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            vars: Box::new(pgx_db::meta::Vars::default()),
            error: None,
            last_sql: Some("alter table public.users add column x int".into()),
            cancelled: false,
            output_file: None,
        }));
        assert!(state.pending_catalog_refresh);

        let mut state = completion_state("", vec![table("public", "users")]);
        state.reduce(Action::DbEvent(DbEvent::BatchDone {
            sets: Vec::new(),
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            vars: Box::new(pgx_db::meta::Vars::default()),
            error: Some("boom".into()),
            last_sql: Some("drop table public.users".into()),
            cancelled: false,
            output_file: None,
        }));
        assert!(!state.pending_catalog_refresh);
    }

    #[test]
    fn history_uses_connection_identity_tag() {
        let mut state = AppState {
            connection_label: "postgres://ada:***@db:5432/app".into(),
            connection_identity: "ada@db:5432/app?sslmode=require".into(),
            ..AppState::default()
        };
        state.pending_history = Some(super::RunRequest {
            sql: "select 1".into(),
            start: 0,
        });
        state.record_history(std::time::Duration::from_millis(2), true, None, Some(1));
        let entry = state.history.entries().last().expect("history entry");
        assert_eq!(entry.connection, "ada@db:5432/app?sslmode=require");
        assert_ne!(entry.connection, state.connection_label);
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
    fn editor_horizontal_scroll_action_clamps() {
        let mut state = AppState {
            term_size: (40, 12),
            editor: pgx_edit::editor::EditorState::new(&"x".repeat(200)),
            ..AppState::default()
        };
        state
            .editor
            .set_selection(pgx_edit::selection::Selection::point(0));
        state.reduce(Action::EditorScrollHorizontal(8));
        assert_eq!(state.editor.left_col, 8);
        state.reduce(Action::EditorScrollHorizontal(-100));
        assert_eq!(state.editor.left_col, 0);
        state.reduce(Action::EditorScrollHorizontal(1000));
        assert!(state.editor.left_col > 100);
    }

    #[test]
    fn tree_horizontal_scroll_action_clamps() {
        let mut state = AppState {
            term_size: (80, 24),
            ..AppState::default()
        };
        state.tree.set_roots(vec![pgx_ui::tree::TreeNode {
            id: "public.very_long_table_name".into(),
            label: "very_long_table_name".into(),
            leaf: true,
            expanded: false,
            children: Vec::new(),
        }]);
        state.reduce(Action::TreeScrollHorizontal(4));
        assert_eq!(state.tree.left, 4);
        state.reduce(Action::TreeScrollHorizontal(-100));
        assert_eq!(state.tree.left, 0);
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
        assert_eq!(state.layout.editor_height, 0.25);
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
        state.completion.set_pool(vec![
            pgx_ui::completion::Candidate {
                label: "zzz_select".into(),
                detail: String::new(),
            },
            pgx_ui::completion::Candidate {
                label: "select".into(),
                detail: String::new(),
            },
        ]);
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
        assert_eq!(state.editor.buffer.text(), "select 'from users' ");
        assert_eq!(
            state.editor.selection.head(),
            state.editor.buffer.len_chars()
        );
    }

    #[test]
    fn insert_shortcuts_edit_words_lines_and_clear() {
        use pgx_edit::keymap::Key;
        use pgx_edit::selection::Selection;
        let mut state = AppState::default();
        state.editor.set_mode(pgx_edit::mode::Mode::Insert);
        state.editor.set_text("select alpha beta");
        state.reduce(Action::EditorKey(Key::CtrlBackspace));
        assert_eq!(state.editor.buffer.text(), "select alpha ");
        state.editor.set_text("one two three");
        state.editor.set_selection(Selection::point(4));
        state.reduce(Action::EditorKey(Key::CtrlDelete));
        assert_eq!(state.editor.buffer.text(), "one three");
        state.editor.set_text("one\ntwo\nthree");
        state.reduce(Action::EditorKey(Key::Ctrl('k')));
        assert_eq!(state.editor.buffer.text(), "one\ntwo");
        state.reduce(Action::EditorKey(Key::Ctrl('l')));
        assert!(state.editor.buffer.is_empty());
        assert_eq!(state.editor.mode, pgx_edit::mode::Mode::Insert);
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

    fn run_command(state: &mut AppState, command: &str) {
        state.reduce(Action::SetMode(Mode::Command));
        for ch in command.chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
    }

    #[test]
    fn startup_picker_selects_last_and_queues_saved_connection() {
        use pgx_db::connections::SavedConnection;
        let mut state = AppState::default();
        state.connections.upsert(
            SavedConnection::new(
                "dev",
                "localhost",
                5432,
                "dev",
                None,
                "devdb",
                SslMode::Prefer,
            )
            .unwrap(),
        );
        state.connections.upsert(
            SavedConnection::new(
                "prod",
                "db.internal",
                5432,
                "app",
                None,
                "prod",
                SslMode::Require,
            )
            .unwrap(),
        );
        state.last_connection = Some("dev".into());
        state.reduce(Action::PickerOpenStartup);
        assert!(state.picker.open);
        assert_eq!(state.picker_mode, PickerMode::Connections);
        let selected = state.picker.selected_item().expect("selection");
        assert_eq!(selected.value, "dev");
        assert!(selected.label.contains('★'));
        state.reduce(Action::PickerAccept);
        assert!(!state.picker.open);
        assert_eq!(
            state
                .pending_connect_saved
                .as_ref()
                .map(|e| e.name.as_str()),
            Some("dev")
        );
        assert_eq!(state.last_connection.as_deref(), Some("dev"));
    }

    #[test]
    fn editor_search_regex_count_replace_and_toggles() {
        use pgx_edit::keymap::Key;
        let mut state = AppState {
            editor: pgx_edit::editor::EditorState::new("foo bar FOO baz"),
            ..AppState::default()
        };
        state.editor.set_mode(pgx_edit::mode::Mode::Normal);
        state.reduce(Action::EditorKey(Key::Char('/')));
        assert!(state.editor_searching);
        state.reduce(Action::EditorKey(Key::Ctrl('r')));
        assert!(state.editor_search_regex);
        for ch in "f.o".chars() {
            state.reduce(Action::EditorKey(Key::Char(ch)));
        }
        assert!(
            state.status_message.contains("2 matches"),
            "{}",
            state.status_message
        );
        assert!(state.status_message.contains("regex"));
        // Search finds the first match.
        state.reduce(Action::EditorKey(Key::Enter));
        assert!(!state.editor_searching);
        assert_eq!(state.editor.selection.range(), (0, 3));
        // Replace prompt: pattern then Tab replacement, Enter apply.
        state.reduce(Action::EditorKey(Key::Char('/')));
        state.reduce(Action::EditorKey(Key::Ctrl('r')));
        for ch in "f.o".chars() {
            state.reduce(Action::EditorKey(Key::Char(ch)));
        }
        state.reduce(Action::EditorKey(Key::Tab));
        assert!(state.editor_search_replacing);
        state.reduce(Action::EditorKey(Key::Char('X')));
        state.reduce(Action::EditorKey(Key::Enter));
        assert_eq!(state.editor.buffer.text(), "X bar X baz");
        assert!(state.status_message.contains("replaced 2 matches"));
        // Command API honors regex toggle and can format.
        state.editor.set_mode(pgx_edit::mode::Mode::Normal);
        run_command(&mut state, "replace X Y");
        assert_eq!(state.editor.buffer.text(), "Y bar Y baz");
        run_command(&mut state, "set regex off");
        run_command(&mut state, "replace Y Z");
        assert_eq!(state.editor.buffer.text(), "Z bar Z baz");
    }

    #[test]
    fn editor_format_whitespace_wrap_and_file_commands() {
        let dir = std::env::temp_dir().join(format!(
            "pgx-editor-files-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let init = dir.join("init.sql");
        std::fs::write(&init, "select id, name from users where active = true;\n").unwrap();
        let mut state = AppState {
            connected: true,
            editor: pgx_edit::editor::EditorState::new(""),
            ..AppState::default()
        };
        run_command(&mut state, &format!("open {}", init.display()));
        assert_eq!(
            state.editor.buffer.text(),
            "select id, name from users where active = true;\n"
        );
        assert_eq!(
            state.tabs.active_tab().map(|t| t.name.as_str()),
            Some("init.sql")
        );
        let canonical = std::fs::canonicalize(&init)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            state.recent_files.first().map(String::as_str),
            Some(canonical.as_str())
        );
        run_command(&mut state, "open");
        assert_eq!(state.picker_mode, PickerMode::RecentFiles);
        assert!(state.picker.open);
        state.reduce(Action::PickerCancel);
        run_command(&mut state, "recent");
        assert_eq!(state.picker_mode, PickerMode::RecentFiles);
        state.reduce(Action::PickerCancel);
        run_command(&mut state, "rename init");
        assert_eq!(
            state.tabs.active_tab().map(|t| t.name.as_str()),
            Some("init")
        );
        run_command(&mut state, "format");
        assert_eq!(
            state.editor.buffer.text(),
            "SELECT id, name\nFROM users\nWHERE active = true;\n"
        );
        let out = dir.join("out.sql");
        run_command(&mut state, &format!("write {}", out.display()));
        assert!(out.exists());
        run_command(&mut state, "set ws on");
        assert!(state.editor.show_whitespace);
        run_command(&mut state, "set wrap on");
        assert!(state.editor.wrap);
        // runfile opens and queues the whole buffer for execution.
        let run = dir.join("runme.sql");
        std::fs::write(&run, "select 42;\n").unwrap();
        run_command(&mut state, &format!("runfile {}", run.display()));
        assert_eq!(state.editor.buffer.text(), "select 42;\n");
        assert_eq!(
            state.pending_run.as_ref().map(|r| r.sql.as_str()),
            Some("select 42;\n")
        );
        assert!(state.running);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn grid_column_picker_hides_and_widths_persist() {
        let mut state = AppState {
            results: vec![{
                let mut set =
                    pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO);
                set.columns = vec!["id".into(), "name".into(), "spare".into()];
                set.rows = vec![vec![Some("1".into()), Some("Ada".into()), None]];
                set
            }],
            result_sql: Some("select id, name, spare from public.users".into()),
            ..AppState::default()
        };
        state.grid.ensure_widths(3);
        state.reduce(Action::PickerOpenColumns);
        assert_eq!(state.picker_mode, PickerMode::Columns);
        assert!(state.picker.items[0].label.starts_with("[x]"));
        state.picker.selected = 1;
        state.reduce(Action::PickerAccept);
        assert!(state.grid.hidden_columns.contains(&1));
        assert_eq!(state.picker_mode, PickerMode::Columns, "picker stays open");
        state.reduce(Action::PickerCancel);
        assert!(!state.picker.open);

        state.reduce(Action::GridResize { col: 0, delta: 4 });
        let key = super::column_width_key("select id, name, spare from public.users");
        let saved = state.column_widths.get(&key).cloned().unwrap();
        assert_eq!(saved[0], state.grid.widths[0]);
        // New results for the same query restore saved widths.
        let widths = state.grid.widths.clone();
        state.grid.widths.clear();
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: vec![{
                let mut set =
                    pgx_db::result::ResultSet::new("SELECT 1".into(), std::time::Duration::ZERO);
                set.columns = vec!["id".into(), "name".into(), "spare".into()];
                set.rows = Vec::new();
                set
            }],
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            sql: Some("select id, name, spare from public.users".into()),
        }));
        assert_eq!(state.grid.widths, widths);
    }

    #[test]
    fn help_tabs_export_and_theme_gallery_preview() {
        let dir = std::env::temp_dir().join(format!(
            "pgx-help-export-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = AppState::default();
        state.reduce(Action::HelpOpen);
        state.reduce(Action::HelpTab(pgx_ui::help::HelpTab::Commands));
        assert_eq!(state.help_tab, pgx_ui::help::HelpTab::Commands);
        state.reduce(Action::HelpNextTab(false));
        assert_eq!(state.help_tab, pgx_ui::help::HelpTab::Schema);
        state.reduce(Action::HelpNextTab(true));
        assert_eq!(state.help_tab, pgx_ui::help::HelpTab::Commands);
        let path = dir.join("help.md");
        run_command(&mut state, &format!("help export {}", path.display()));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("## Keys"), "{text}");
        assert!(text.contains("## Commands"), "{text}");
        assert!(text.contains(":runfile"), "{text}:runfile");
        // Theme gallery previews on move and restores on Esc.
        state.reduce(Action::PickerOpenThemes);
        assert_eq!(state.theme_name, "vscode");
        state.reduce(Action::PickerMove(true));
        assert_eq!(state.theme_name, "petrol");
        state.reduce(Action::PickerCancel);
        assert_eq!(state.theme_name, "vscode");
        state.reduce(Action::PickerOpenThemes);
        state.reduce(Action::PickerMove(true));
        state.reduce(Action::PickerAccept);
        assert_eq!(state.theme_name, "petrol");
        assert!(state.theme_preview_original.is_none());
        // Palette editor and theme import persist a custom theme.
        run_command(&mut state, "theme edit accent #123456");
        assert_eq!(state.theme_name, "custom");
        assert_eq!(state.theme.accent, "#123456");
        assert!(state.custom_theme.is_some());
        state.reduce(Action::PickerOpenThemes);
        assert!(state.picker.items.iter().any(|item| item.value == "custom"));
        state.reduce(Action::PickerCancel);
        let theme_path = dir.join("custom-theme.toml");
        std::fs::write(&theme_path, "accent = \"#abcdef\"\n").unwrap();
        run_command(
            &mut state,
            &format!("theme import {}", theme_path.display()),
        );
        assert_eq!(state.theme_name, "custom");
        assert_eq!(state.theme.accent, "#abcdef");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn plans_history_compare_and_lineage() {
        let mut state = AppState {
            connected: true,
            ..AppState::default()
        };
        let plan_result = |text: &str| {
            let mut set =
                pgx_db::result::ResultSet::new("EXPLAIN".into(), std::time::Duration::ZERO);
            set.columns = vec!["QUERY PLAN".into()];
            set.rows = text
                .lines()
                .map(|line| vec![Some(line.to_owned())])
                .collect();
            vec![set]
        };
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: plan_result(
                "Seq Scan on users  (cost=0.00..1.00 rows=1 width=4) (actual time=0.01..0.02 rows=1 loops=1)\nPlanning Time: 0.1 ms",
            ),
            elapsed: std::time::Duration::from_millis(1),
            txn: "Idle".into(),
            sql: Some("EXPLAIN (ANALYZE) SELECT * FROM users".into()),
        }));
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: plan_result(
                "Index Scan using users_pkey on users  (cost=0.15..8.17 rows=1 width=4) (actual time=0.02..0.03 rows=1 loops=1)\nPlanning Time: 0.2 ms",
            ),
            elapsed: std::time::Duration::from_millis(1),
            txn: "Idle".into(),
            sql: Some("EXPLAIN (ANALYZE) SELECT * FROM users WHERE id = 1".into()),
        }));
        assert_eq!(state.saved_plans.len(), 2);
        state.reduce(Action::ComparePlans);
        assert!(state.pager.open);
        let text = state.pager.text.clone();
        assert!(text.contains("EXPLAIN comparison"), "{text}");
        assert!(text.contains("+ "), "{text}");
        assert!(text.contains("- "), "{text}");
        state.reduce(Action::PagerClose);
        state.reduce(Action::PickerOpenPlans);
        assert_eq!(state.picker_mode, PickerMode::Plans);
        assert_eq!(state.picker.items.len(), 2);
        state.reduce(Action::PickerAccept);
        assert!(state.results[0].columns[0] == "QUERY PLAN");
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: plan_result("Seq Scan on users"),
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            sql: Some("EXPLAIN SELECT * FROM users WHERE name = 'Ada'".into()),
        }));
        state.reduce(Action::ShowLineage);
        assert!(state.pager.open);
        let lineage = state.pager.text.clone();
        assert!(lineage.contains("users"), "{lineage}");
        assert!(lineage.contains("name"), "{lineage}");
    }

    #[test]
    fn pinned_results_browse_and_compare() {
        let mut state = AppState {
            results: vec![{
                let mut set =
                    pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO);
                set.columns = vec!["id".into(), "name".into()];
                set.rows = vec![
                    vec![Some("1".into()), Some("Ada".into())],
                    vec![Some("2".into()), Some("Grace".into())],
                ];
                set
            }],
            result_sql: Some("select id, name from users".into()),
            ..AppState::default()
        };
        state.reduce(Action::GridPinResult);
        assert_eq!(state.pinned_results.len(), 1);
        assert_eq!(state.toasts.text(), Some("result pinned"));
        state.results[0].rows.pop();
        state.results[0].rows[0][1] = Some("Changed".into());
        run_command(&mut state, "compare");
        assert!(state.pager.open);
        let text = state.pager.text.clone();
        assert!(text.contains("pinned:"), "{text}");
        assert!(text.contains("Ada"), "{text}");
        assert!(text.contains("Changed"), "{text}");
        state.reduce(Action::PagerClose);
        state.reduce(Action::PickerOpenPinned);
        assert_eq!(state.picker_mode, PickerMode::PinnedResults);
        state.reduce(Action::PickerAccept);
        assert_eq!(state.results[0].rows.len(), 2);
        assert_eq!(state.results[0].rows[0][1].as_deref(), Some("Ada"));
    }

    #[test]
    fn inline_edit_stage_rollback_delete_insert_and_commit() {
        let mut state = AppState {
            connected: true,
            results: vec![{
                let mut set =
                    pgx_db::result::ResultSet::new("SELECT 2".into(), std::time::Duration::ZERO);
                set.columns = vec!["id".into(), "name".into()];
                set.rows = vec![
                    vec![Some("1".into()), Some("Ada".into())],
                    vec![Some("2".into()), Some("Grace".into())],
                ];
                set
            }],
            result_sql: Some("select id, name from public.users".into()),
            ..AppState::default()
        };
        state.grid.ensure_widths(2);
        state.grid.col = 1;
        state.reduce(Action::DataEditCell);
        assert_eq!(state.mode, Mode::Command);
        assert!(state.data_edit_prompt.is_some());
        for ch in "Ada2".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert_eq!(state.mode, Mode::Normal);
        assert_eq!(state.data_edits.len(), 1);
        assert_eq!(
            state.data_edits[0].sql,
            "UPDATE \"public\".\"users\" SET \"name\" = 'Ada2' WHERE \"id\" = '1'"
        );
        assert_eq!(state.results[0].rows[0][1].as_deref(), Some("Ada2"));
        // Empty input stages NULL.
        state.reduce(Action::DataEditCell);
        state.reduce(Action::CommandSubmit);
        assert_eq!(state.results[0].rows[0][1], None);
        assert!(state.data_edits[1].sql.contains("SET \"name\" = NULL"));
        // Rollback restores both edits.
        state.reduce(Action::DataEditRollback);
        assert!(state.data_edits.is_empty());
        assert_eq!(state.results[0].rows[0][1].as_deref(), Some("Ada"));

        // Delete row and rollback restores it.
        state.grid.row = 1;
        state.reduce(Action::DataDeleteRow);
        assert_eq!(state.results[0].rows.len(), 1);
        assert!(
            state.data_edits[0]
                .sql
                .starts_with("DELETE FROM \"public\".\"users\"")
        );
        state.reduce(Action::DataEditRollback);
        assert_eq!(state.results[0].rows.len(), 2);

        // Insert row command stages SQL; commit queues a transaction.
        run_command(&mut state, "insert-row id=3 name=Linus");
        assert_eq!(state.data_edits.len(), 1);
        assert!(
            state.data_edits[0]
                .sql
                .contains("INSERT INTO \"public\".\"users\"")
        );
        state.grid.row = 0;
        state.grid.col = 1;
        state.reduce(Action::DataEditCell);
        for ch in "Ada3".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        state.reduce(Action::DataEditCommit);
        let run = state.pending_run.as_ref().expect("commit queued");
        assert!(run.sql.starts_with("BEGIN;\n"), "{}", run.sql);
        assert!(run.sql.contains("INSERT INTO"), "{}", run.sql);
        assert!(run.sql.ends_with("COMMIT;"), "{}", run.sql);
        assert!(state.data_edit_commit_running);
        state.reduce(Action::DbEvent(DbEvent::Results {
            sets: Vec::new(),
            elapsed: std::time::Duration::ZERO,
            txn: "Idle".into(),
            sql: None,
        }));
        assert!(state.data_edits.is_empty());
        assert!(!state.data_edit_commit_running);
        assert!(state.status_message.contains("edits committed"));

        // Read-only refuses edits.
        state.read_only = true;
        state.reduce(Action::DataEditCell);
        assert!(state.data_edit_prompt.is_none());
        assert!(state.status_message.contains("read-only"));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn export_dialog_and_recent_directories() {
        let dir = std::env::temp_dir().join(format!("pgx-export-dialog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = AppState::default();
        let mut set = ResultSet::new("select id".into(), std::time::Duration::ZERO);
        set.columns = vec!["id".into()];
        set.rows = vec![vec![Some("1".into())]];
        state.results = vec![set];
        state.recent_export_dirs = vec![dir.to_string_lossy().into_owned()];

        state.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
        let dialog = state.export_dialog.as_ref().expect("dialog");
        assert_eq!(dialog.format, pgx_db::export::Format::Csv);
        assert!(dialog.path.ends_with("export.csv"));
        assert!(dialog.path.starts_with(dir.to_string_lossy().as_ref()));
        state.reduce(Action::ExportDialogField(false));
        assert_eq!(state.export_dialog.as_ref().unwrap().field, 0);
        state.reduce(Action::ExportDialogValue(true));
        assert_eq!(
            state.export_dialog.as_ref().unwrap().format,
            pgx_db::export::Format::Tsv
        );
        assert!(
            state
                .export_dialog
                .as_ref()
                .unwrap()
                .path
                .ends_with("export.tsv")
        );
        state.reduce(Action::ExportDialogField(true));
        state.reduce(Action::ExportDialogChar('!'));
        assert!(
            state
                .export_dialog
                .as_ref()
                .unwrap()
                .path
                .ends_with("export.tsv!")
        );
        state.reduce(Action::ExportDialogBackspace);
        state.reduce(Action::ExportDialogSubmit);
        assert!(state.export_dialog.is_none());
        assert!(
            state.status_message.contains("exported 1 rows"),
            "{}",
            state.status_message
        );
        assert!(std::path::Path::new(&state.recent_export_dirs[0]).is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn export_dialog_submit_requires_path_without_closing() {
        let mut state = AppState::default();
        let mut set = ResultSet::new("select id".into(), std::time::Duration::ZERO);
        set.columns = vec!["id".into()];
        set.rows = vec![vec![Some("1".into())]];
        state.results = vec![set];
        state.reduce(Action::ExportDialogOpen(pgx_db::export::Format::Csv));
        state.export_dialog.as_mut().unwrap().path.clear();
        state.reduce(Action::ExportDialogSubmit);
        assert_eq!(state.status_message, "export path required");
        assert!(state.export_dialog.is_some());
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn command_success_keeps_config_save_failure_suffix() {
        let mut state = AppState::default();
        state.config_path = Some(std::env::temp_dir());
        run_command(&mut state, "keymap reset");
        assert!(state.status_message.contains("keymap reset"));
        assert!(state.status_message.contains("config save failed"));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn copy_wizard_preview_mapping_and_read_only_guard() {
        let dir = std::env::temp_dir().join(format!("pgx-copy-wizard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("users.csv");
        std::fs::write(&file, "id,email\n1,alpha\n2,beta\n").unwrap();
        let mut state = AppState::default();
        state.reduce(Action::CopyWizardOpen);
        assert!(state.copy_wizard.is_some());
        state.reduce(Action::CopyWizardField(true));
        state.reduce(Action::CopyWizardField(true));
        state.reduce(Action::CopyWizardChar('u'));
        assert_eq!(state.copy_wizard.as_ref().unwrap().table, "u");
        state.reduce(Action::CopyWizardBackspace);
        state.copy_wizard.as_mut().unwrap().table = "users".into();
        state.reduce(Action::CopyWizardField(true));
        state.copy_wizard.as_mut().unwrap().path = file.to_string_lossy().into_owned();
        state.reduce(Action::CopyWizardChar('x'));
        state.reduce(Action::CopyWizardBackspace);
        let preview = &state.copy_wizard.as_ref().unwrap().preview;
        assert!(
            preview
                .iter()
                .any(|line| line.contains("mapping: id, email")),
            "{preview:?}"
        );
        assert!(
            preview.iter().any(|line| line.contains("row: 1,alpha")),
            "{preview:?}"
        );
        // Export preview uses catalog columns.
        state
            .tree_nodes
            .insert("public.users".into(), table("public", "users"));
        state.rebuild_completion_snapshot();
        state.reduce(Action::CopyWizardCycleDirection);
        assert_eq!(
            state.copy_wizard.as_ref().unwrap().direction,
            super::CopyDirection::Export
        );
        let preview = &state.copy_wizard.as_ref().unwrap().preview;
        assert!(
            preview.iter().any(|line| line.contains("export: users")),
            "{preview:?}"
        );
        // Read-only rejects imports.
        state.reduce(Action::CopyWizardCycleDirection);
        state.read_only = true;
        state.reduce(Action::CopyWizardSubmit);
        assert!(state.copy_wizard.is_some(), "wizard kept on rejection");
        assert!(
            state.status_message.contains("read-only"),
            "{}",
            state.status_message
        );
        state.read_only = false;
        state.reduce(Action::CopyWizardSubmit);
        assert!(state.copy_wizard.is_none());
        let request = state.pending_copy.as_ref().expect("copy queued");
        assert_eq!(request.table, "users");
        assert_eq!(request.direction, super::CopyDirection::Import);
        state.copy_running = true;
        state.reduce(Action::CancelCopy);
        assert!(state.pending_cancel_copy);
        state.reduce(Action::DbEvent(DbEvent::CopyDone {
            ok: false,
            message: "cancelled".into(),
        }));
        assert!(!state.copy_running);
        assert!(!state.pending_cancel_copy);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn terminal_theme_import_and_diff_command_validation() {
        let dir = std::env::temp_dir().join(format!("pgx-theme-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let scheme = dir.join("xresources.conf");
        std::fs::write(
            &scheme,
            "*.background: #101010\n*.foreground: #eeeeee\n*.color4: #123456\n*.color1: #ff0000\n",
        )
        .unwrap();
        let mut state = AppState::default();
        run_command(&mut state, &format!("theme import {}", scheme.display()));
        assert_eq!(state.theme_name, "custom");
        assert_eq!(state.theme.accent, "#123456");
        assert_eq!(state.theme.error, "#ff0000");
        assert!(state.custom_theme.is_some());
        run_command(&mut state, "diff only-one");
        assert!(
            state.status_message.contains("usage: :diff"),
            "{}",
            state.status_message
        );
        run_command(&mut state, "copywizard");
        assert!(state.copy_wizard.is_some());
        run_command(&mut state, "snippets manage");
        assert!(state.snippet_manager.is_some());
        state.reduce(Action::SnippetManagerCancel);
        run_command(&mut state, "keymap");
        assert!(state.keymap_editor.is_some());
        state.reduce(Action::KeymapEditorCancel);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn snippet_manager_create_edit_delete() {
        let dir = std::env::temp_dir().join(format!("pgx-snippet-manager-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = AppState::default();
        state.snippets_path = Some(dir.join("snippets.toml"));
        state.reduce(Action::SnippetManagerOpen);
        state.reduce(Action::SnippetManagerNew);
        for ch in "count".chars() {
            state.reduce(Action::SnippetManagerChar(ch));
        }
        state.reduce(Action::SnippetManagerField(true));
        for ch in "select count(*) from users".chars() {
            state.reduce(Action::SnippetManagerChar(ch));
        }
        state.reduce(Action::SnippetManagerField(true));
        for ch in "row counter".chars() {
            state.reduce(Action::SnippetManagerChar(ch));
        }
        state.reduce(Action::SnippetManagerSave);
        assert_eq!(
            state.snippets.get("count").map(|s| s.body.as_str()),
            Some("select count(*) from users")
        );
        assert!(dir.join("snippets.toml").exists());
        state.reduce(Action::SnippetManagerEdit);
        assert!(state.snippet_manager.as_ref().unwrap().editing.is_some());
        state
            .snippet_manager
            .as_mut()
            .unwrap()
            .editing
            .as_mut()
            .unwrap()
            .field = 1;
        for ch in " limit 10".chars() {
            state.reduce(Action::SnippetManagerChar(ch));
        }
        state.reduce(Action::SnippetManagerSave);
        assert!(
            state
                .snippets
                .get("count")
                .unwrap()
                .body
                .ends_with(" limit 10")
        );
        state.reduce(Action::SnippetManagerDelete);
        assert!(state.snippets.get("count").is_none());
        state.reduce(Action::SnippetManagerCancel);
        assert!(state.snippet_manager.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn keymap_editor_rebinds_detects_conflict_and_resets() {
        let mut state = AppState::default();
        state.reduce(Action::KeymapEditorOpen);
        let entries = state.keymap_entries();
        let undo_index = entries.iter().position(|(id, _, _)| id == "undo").unwrap();
        state.keymap_editor.as_mut().unwrap().selected = undo_index;
        state.reduce(Action::KeymapEditorCaptureStart);
        state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Ctrl(
            'z',
        )));
        state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Enter));
        assert!(
            state.keymap_overrides.contains_key("undo"),
            "{:?}",
            state.keymap_overrides
        );
        assert!(matches!(
            state.keymap.lookup(&[pgx_edit::keymap::Key::Ctrl('z')]),
            Some(pgx_edit::command::Command::Undo)
        ));
        // Conflict with an existing binding is reported, not applied.
        let before = state.keymap_overrides.clone();
        state.reduce(Action::KeymapEditorCaptureStart);
        state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Char(
            'h',
        )));
        state.reduce(Action::KeymapEditorCaptureKey(pgx_edit::keymap::Key::Enter));
        assert!(state.keymap_editor.as_ref().unwrap().conflict.is_some());
        assert_eq!(state.keymap_overrides, before);
        state.reduce(Action::KeymapEditorClear);
        assert!(!state.keymap_overrides.contains_key("undo"));
        state.reduce(Action::KeymapEditorReset);
        assert!(state.keymap_overrides.is_empty());
        state.reduce(Action::KeymapEditorCancel);
        assert!(state.keymap_editor.is_none());
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn macro_record_save_play_and_danger_guard() {
        let mut state = AppState::default();
        state.connected = true;
        run_command(&mut state, "macro record daily");
        assert!(state.macro_recording.is_some());
        state.launch_request(super::RunRequest {
            sql: "select 1".into(),
            start: 0,
        });
        state.running = false;
        run_command(&mut state, "macro stop");
        assert!(state.macro_recording.is_none());
        assert_eq!(state.macros.get("daily").unwrap().body, "select 1");
        state.reduce(Action::MacroManagerOpen);
        assert!(state.macro_manager.is_some());
        state.reduce(Action::MacroManagerPlay);
        assert!(state.pending_run.is_some());
        assert!(state.macro_manager.is_none());
        // Dangerous macro still uses the confirm dialog.
        state.pending_run = None;
        state.running = false;
        run_command(&mut state, "macro add dangerous drop table users");
        state.play_macro("dangerous");
        assert!(state.pending_confirm.is_some());
        assert!(state.pending_run.is_none());
        state.reduce(Action::ConfirmDangerous);
        assert!(state.pending_run.is_some());
        // Palette can open macro manager.
        state.reduce(Action::PickerOpenCommands);
        assert!(
            state
                .picker
                .items
                .iter()
                .any(|item| item.value == "macro_manager")
        );
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn session_saves_and_restores_per_connection() {
        let mut state = AppState::default();
        let identity_a = "u@a:5432/db?sslmode=prefer";
        let identity_b = "u@b:5432/db?sslmode=prefer";
        state.reduce(Action::DbEvent(DbEvent::Connected {
            label: "a".into(),
            identity: identity_a.into(),
        }));
        state.editor = pgx_edit::editor::EditorState::new("select 42");
        state.sync_active_tab();
        state.layout.tree_width = 0.3;
        state.last_sql = Some("select 42".into());
        state.history_selected = 4;
        // Switching to B persists A's session.
        state.reduce(Action::DbEvent(DbEvent::Connected {
            label: "b".into(),
            identity: identity_b.into(),
        }));
        let saved = state.sessions.get(identity_a).expect("session A saved");
        assert_eq!(saved.tabs[0].text, "select 42");
        assert_eq!(saved.tree_width, Some(0.3));
        assert_eq!(saved.last_query.as_deref(), Some("select 42"));
        // Switching back restores it.
        state.editor = pgx_edit::editor::EditorState::new("-- B");
        state.layout.tree_width = 0.15;
        state.last_sql = None;
        state.reduce(Action::DbEvent(DbEvent::Connected {
            label: "a".into(),
            identity: identity_a.into(),
        }));
        assert_eq!(state.editor.buffer.text(), "select 42");
        assert_eq!(state.layout.tree_width, 0.3);
        assert_eq!(state.last_sql.as_deref(), Some("select 42"));
        assert!(state.status_message.contains("session restored"));
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn connection_manager_duplicate_rename_copy_and_test() {
        let dir = std::env::temp_dir().join(format!("pgx-conn-actions-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut state = AppState::default();
        state.connections_path = Some(dir.join("connections.toml"));
        state.connections.upsert(
            SavedConnection::new(
                "dev",
                "localhost",
                5432,
                "ada",
                None,
                "app",
                pgx_db::config::SslMode::Prefer,
            )
            .unwrap(),
        );
        state.reduce(Action::ConnDuplicate);
        assert!(state.connections.get("dev-2").is_some());
        assert_eq!(state.status_message, "duplicated as dev-2");
        state.reduce(Action::ConnSelect(0));
        state.reduce(Action::ConnCopyHandle);
        assert_eq!(
            state.pending_clipboard.as_deref(),
            Some("ada@localhost:5432/app")
        );
        state.reduce(Action::ConnTest);
        assert_eq!(
            state
                .pending_conn_test
                .as_ref()
                .map(|entry| entry.name.as_str()),
            Some("dev")
        );
        // Typing a new name in the rename prompt renames the selected entry.
        state.reduce(Action::ConnSelect(0));
        state.reduce(Action::ConnRename);
        assert_eq!(state.mode, Mode::Command);
        assert_eq!(state.command, "conn rename ");
        for ch in "primary".chars() {
            state.reduce(Action::CommandInsert(ch));
        }
        state.reduce(Action::CommandSubmit);
        assert!(state.connections.get("primary").is_some());
        assert!(state.connections.get("dev").is_none());
        state.last_connection = Some("primary".into());
        // Explicit old/new rename validation keeps the existing entry.
        run_command(&mut state, "conn rename missing nope");
        assert_eq!(state.status_message, "no such connection: missing");
        // Rename updates last_connection when it pointed at the old name.
        state.connections.upsert(
            SavedConnection::new(
                "primary",
                "localhost",
                5432,
                "ada",
                None,
                "app",
                pgx_db::config::SslMode::Prefer,
            )
            .unwrap(),
        );
        state.last_connection = Some("primary".into());
        run_command(&mut state, "conn rename primary prod");
        assert_eq!(state.last_connection.as_deref(), Some("prod"));
        assert!(state.connections.get("prod").is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[allow(clippy::field_reassign_with_default)]
    fn sort_reset_drag_anchor_notify_badge_pager_flags_and_dialog_actions() {
        let mut state = AppState::default();
        let mut set = ResultSet::new("select id".into(), std::time::Duration::ZERO);
        set.columns = vec!["id".into()];
        set.rows = vec![
            vec![Some("3".into())],
            vec![Some("1".into())],
            vec![Some("2".into())],
        ];
        state.results = vec![set];
        state.grid.col = 0;
        state.reduce(Action::GridSort);
        assert_eq!(state.results[0].rows[0][0].as_deref(), Some("3"));
        assert_eq!(state.results[0].rows[1][0].as_deref(), Some("2"));
        state.reduce(Action::GridSortReset);
        assert_eq!(state.results[0].rows[0][0].as_deref(), Some("3"));
        assert_eq!(state.results[0].rows[1][0].as_deref(), Some("1"));
        assert_eq!(state.results[0].rows[2][0].as_deref(), Some("2"));
        assert!(state.status_message.contains("original order"));
        state.reduce(Action::GridDragStart(2));
        assert_eq!(state.grid_drag_col, Some(2));
        state.reduce(Action::GridDragEnd);
        assert!(state.grid_drag_col.is_none());

        // Unseen NOTIFY badge resets when opening the inbox panel.
        state.reduce(Action::DbEvent(DbEvent::Notify {
            channel: "jobs".into(),
            payload: "done".into(),
        }));
        assert_eq!(state.notifications_unseen, 1);
        state.reduce(Action::PanelSwitch(PanelTab::Output));
        assert_eq!(state.notifications_unseen, 0);

        // Pager search toggles and submit records flags.
        state.reduce(Action::PagerOpen);
        state.reduce(Action::PagerSearchStart);
        for ch in "ID".chars() {
            state.reduce(Action::PagerSearchChar(ch));
        }
        state.reduce(Action::PagerSearchToggleRegex);
        state.reduce(Action::PagerSearchToggleCase);
        state.reduce(Action::PagerSearchSubmit);
        assert!(state.pager.search_regex);
        assert!(state.pager.case_sensitive);
        assert!(state.pager.status.contains("re"), "{}", state.pager.status);
        assert!(state.pager.status.contains("Aa"), "{}", state.pager.status);
        state.reduce(Action::PagerClose);

        // Dangerous statement modal actions.
        state.connected = true;
        state.confirm_dangerous = true;
        state.editor = pgx_edit::editor::EditorState::new("drop table users");
        state.reduce(Action::Run(false));
        assert!(state.pending_confirm.is_some());
        state.reduce(Action::CancelDangerous);
        assert!(state.pending_confirm.is_none());
        state.reduce(Action::Run(false));
        state.reduce(Action::ConfirmDangerous);
        assert!(state.pending_run.is_some());
        assert!(state.pending_confirm.is_none());

        // Connecting cancel request flag.
        state.connecting = true;
        state.reduce(Action::CancelConnect);
        assert!(state.pending_cancel_connect);
        state.reduce(Action::CancelDangerous);

        // Syntax hints feature flag persists through command line.
        run_command(&mut state, "set syntax-hints on");
        assert!(state.syntax_hints);
        run_command(&mut state, "set syntax-hints off");
        assert!(!state.syntax_hints);

        // :export with no args opens dialog; :export csv path writes directly.
        let dir = std::env::temp_dir().join(format!("pgx-export-cmd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("out.csv");
        run_command(&mut state, "export");
        assert!(state.export_dialog.is_some());
        state.reduce(Action::ExportDialogCancel);
        run_command(&mut state, &format!("export csv {}", file.display()));
        assert!(file.exists());
        // :schema export writes SVG when the graph has tables.
        state
            .schema_graph
            .tables
            .push(pgx_db::schema_graph::GraphTable {
                schema: "public".into(),
                name: "users".into(),
                columns: Vec::new(),
            });
        let svg = dir.join("schema.svg");
        run_command(&mut state, &format!("schema export {}", svg.display()));
        assert!(std::fs::read_to_string(&svg).unwrap().contains("<svg"));
        // :config export imports portable keymap/macros.
        let portable = dir.join("portable.toml");
        run_command(&mut state, &format!("config export {}", portable.display()));
        assert!(portable.exists());
        state.keymap_overrides.clear();
        state.macros = pgx_db::macros::Macros::default();
        run_command(&mut state, &format!("config import {}", portable.display()));
        assert!(portable.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reconnect_countdown_error_assistant_and_palette_hints() {
        let mut state = AppState::default();
        state.reduce(Action::DbEvent(DbEvent::Connected {
            label: "postgres://u:***@h/db".into(),
            identity: "u@h:5432/db?sslmode=prefer".into(),
        }));
        assert!(state.last_connected_at.is_some());
        state.reduce(Action::DbEvent(DbEvent::Disconnected));
        assert!(state.connection_lost);
        assert_eq!(state.reconnect_remaining, 5);
        for _ in 0..4 {
            state.reduce(Action::ReconnectTick);
        }
        assert_eq!(state.reconnect_remaining, 1);
        assert!(state.connection_lost);
        state.reduce(Action::ReconnectTick);
        assert!(!state.connection_lost);
        assert!(state.pending_reconnect);
        // Error assistant adds a copyable HINT row and status hint.
        state.reduce(Action::DbEvent(DbEvent::Error {
            message: "password authentication failed for user \"pgx\"".into(),
            position: None,
            buffer_start: 0,
            txn: "Idle".into(),
        }));
        assert_eq!(state.results[0].columns, vec!["kind", "error"]);
        assert!(
            state.results[0]
                .rows
                .iter()
                .any(|row| row[0].as_deref() == Some("HINT"))
        );
        assert!(
            state.status_message.contains("hint:"),
            "{}",
            state.status_message
        );
        // Palette has key hints and context-aware result commands first.
        state.focus = Pane::Results;
        state.reduce(Action::PickerOpenCommands);
        assert!(state.picker.items.iter().any(|item| item.hint == "Space r"));
        let first = &state.picker.items[0].value;
        assert!(
            first.starts_with("copy_")
                || first.starts_with("export_")
                || matches!(
                    first.as_str(),
                    "columns" | "pin_result" | "compare_plans" | "lineage"
                ),
            "unexpected first palette item: {first}"
        );
    }

    #[test]
    fn server_notice_surfaces_in_notifications_and_toast() {
        let mut state = AppState::default();
        state.reduce(Action::DbEvent(DbEvent::Notice {
            severity: "notice".into(),
            message: "relation \"missing\" does not exist, skipping".into(),
        }));
        assert_eq!(state.notifications.len(), 1);
        assert_eq!(state.notifications[0].channel, "NOTICE");
        assert!(state.notifications[0].payload.contains("does not exist"));
        assert_eq!(state.notifications_unseen, 1);
        assert!(state.status_message.contains("relation"));
        assert!(!state.toasts.history().is_empty());
    }
}
