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
    pub values: Vec<String>,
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
    ToggleTree,
    ResizeTreeStep(i8),
    ResizeEditorStep(i8),
    SetMode(Mode),
    CommandInsert(char),
    CommandBackspace,
    CommandClear,
    CommandSubmit,
    SnippetPromptMove(bool),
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
    NotificationsScroll(i16),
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
    GridSortColumn(usize),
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
    PickerOpenDesigns,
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
    GridRangeToggle,
    DataInsertRow,
    DataDuplicateRow,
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
    PickerClick {
        index: usize,
        accept: bool,
    },
    HelpTabIndex(usize),
    ExportDialogClick {
        row: usize,
        submit: bool,
    },
    CopyWizardClick {
        row: usize,
        submit: bool,
    },
    SnippetManagerClick {
        row: usize,
        activate: bool,
    },
    KeymapEditorClick {
        row: usize,
        activate: bool,
    },
    MacroManagerClick {
        row: usize,
        activate: bool,
    },
    SnippetPromptClick(usize),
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
    /// Progressive cursor rows are currently being folded into `results`.
    pub streaming_result: bool,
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
    /// Per-connection `\x` expanded display mode.
    pub expanded_mode: bool,
    pub pending_read_only: Option<bool>,
    pub help_open: bool,
    pub help_scroll: usize,
    pub help_filter: String,
    pub help_searching: bool,
    pub pending_listen: Option<Vec<String>>,
    pub notifications: Vec<NotifyMessage>,
    pub notify_filter: String,
    pub notifications_scroll: usize,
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
    pub design_preview_original: Option<DesignPreviewOriginal>,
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
    Designs,
    RecentFiles,
}

#[derive(Debug, Clone)]
pub struct DesignPreviewOriginal {
    theme: pgx_ui::theme::Theme,
    theme_name: String,
    tree_width: f32,
    editor_height: f32,
    maximized: Option<Pane>,
    compact: bool,
    zebra: bool,
    show_rownums: bool,
    casual_editing: bool,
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
            streaming_result: false,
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
            expanded_mode: false,
            pending_read_only: None,
            help_open: false,
            help_scroll: 0,
            help_filter: String::new(),
            help_searching: false,
            pending_listen: None,
            notifications: Vec::new(),
            notify_filter: String::new(),
            notifications_scroll: 0,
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
            design_preview_original: None,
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
        let action = match self.reduce_grid_dispatch(action) {
            None => return,
            Some(action) => action,
        };
        let action = match self.reduce_browse_dispatch(action) {
            None => return,
            Some(action) => action,
        };
        let action = match self.reduce_workspace_dispatch(action) {
            None => return,
            Some(action) => action,
        };
        let action = match self.reduce_dialogs_dispatch(action) {
            None => return,
            Some(action) => action,
        };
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
            Action::ToggleTree => {
                self.layout.tree_hidden = !self.layout.tree_hidden;
                if self.layout.tree_hidden && self.focus == Pane::Tree {
                    self.focus = Pane::Editor;
                }
                self.status_message = format!(
                    "schema sidebar: {}",
                    if self.layout.tree_hidden {
                        "hidden"
                    } else {
                        "visible"
                    }
                );
                self.persist_settings();
                self.dirty = true;
            }
            Action::ResizeTreeStep(direction) => {
                let delta = f32::from(direction) * 0.02;
                self.layout.tree_width = (self.layout.tree_width + delta).clamp(
                    pgx_ui::layout::TREE_WIDTH_MIN,
                    pgx_ui::layout::TREE_WIDTH_MAX,
                );
                self.layout.tree_hidden = false;
                self.status_message = format!(
                    "sidebar {}%",
                    (self.layout.tree_width * 100.0).round() as u16
                );
                self.persist_settings();
                self.dirty = true;
            }
            Action::ResizeEditorStep(direction) => {
                let delta = f32::from(direction) * 0.02;
                self.layout.editor_height = (self.layout.editor_height + delta).clamp(
                    pgx_ui::layout::EDITOR_HEIGHT_MIN,
                    pgx_ui::layout::EDITOR_HEIGHT_MAX,
                );
                self.status_message = format!(
                    "editor {}%",
                    (self.layout.editor_height * 100.0).round() as u16
                );
                self.persist_settings();
                self.dirty = true;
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
            Action::SnippetPromptMove(forward) => {
                if self.mode == Mode::Command && self.snippet_prompt.is_some() {
                    self.move_snippet_prompt(forward);
                    self.dirty = true;
                }
            }
            Action::SnippetPromptClick(index) => {
                if self.mode == Mode::Command
                    && let Some(prompt) = self.snippet_prompt.as_mut()
                    && !prompt.names.is_empty()
                {
                    let value = std::mem::take(&mut self.command);
                    let current = prompt.index.min(prompt.names.len() - 1);
                    prompt.values[current] = value;
                    prompt.index = index.min(prompt.names.len() - 1);
                    self.command = prompt.values[prompt.index].clone();
                    let name = prompt.current_name().to_owned();
                    self.status_message = format!("fill {{{name}}}");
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
                self.notifications_scroll = 0;
                self.dirty = true;
            }
            Action::NotificationsFilterCancel => {
                self.notifications_filtering = false;
                self.notify_filter.clear();
                self.notifications_scroll = 0;
                self.dirty = true;
            }
            Action::NotificationsClear => {
                self.notifications.clear();
                self.notifications_unseen = 0;
                self.notify_filter.clear();
                self.notifications_scroll = 0;
                self.notifications_filtering = false;
                self.status_message = "notifications cleared".into();
                self.dirty = true;
            }
            Action::NotificationsScroll(delta) => {
                let total = self.notifications_filtered().len();
                self.notifications_scroll = (self.notifications_scroll as i32 + i32::from(delta))
                    .clamp(0, total.saturating_sub(1) as i32)
                    as usize;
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
                let mut items = vec![
                    pgx_ui::context_menu::Item {
                        id: "copy_cell",
                        label: if self.grid.selection_anchor.is_some() {
                            "copy selection"
                        } else {
                            "copy cell"
                        },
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
                ];
                items.push(pgx_ui::context_menu::Item {
                    id: "duplicate_row",
                    label: "duplicate row",
                });
                items.push(pgx_ui::context_menu::Item {
                    id: "insert_row",
                    label: "insert row…",
                });
                self.context.show(x, y, items);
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
                    Some("duplicate_row") => self.reduce(Action::DataDuplicateRow),
                    Some("insert_row") => self.reduce(Action::DataInsertRow),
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
            Action::HelpTabIndex(index) => {
                if let Some(tab) = pgx_ui::help::HelpTab::ALL.get(index).copied() {
                    self.reduce(Action::HelpTab(tab));
                }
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
            other => unreachable!("unhandled action: {other:?}"),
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
                let themes = pgx_ui::theme::BUILTIN_THEMES;
                let index = themes
                    .iter()
                    .position(|name| *name == self.theme_name.as_str())
                    .unwrap_or(0);
                let name = themes[(index + 1) % themes.len()];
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
            8 => {
                let designs = pgx_ui::design::DESIGNS;
                let index = pgx_ui::design::active(
                    &self.theme_name,
                    &self.layout,
                    self.grid.zebra,
                    self.grid.show_rownums,
                    self.casual_editing,
                )
                .and_then(|active| designs.iter().position(|design| design.name == active.name))
                .map(|index| (index + 1) % designs.len())
                .unwrap_or(0);
                self.apply_design(designs[index].name);
            }
            9 => {
                self.layout.compact = !self.layout.compact;
                self.status_message = format!(
                    "compact density: {}",
                    if self.layout.compact { "on" } else { "off" }
                );
            }
            _ => {
                self.status_message = "h/l to adjust".into();
            }
        }
        if matches!(self.settings_selected, 0 | 3 | 4 | 5 | 6 | 7 | 9) {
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
            compact: self.layout.compact,
            tree_hidden: self.layout.tree_hidden,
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

    fn move_snippet_prompt(&mut self, forward: bool) {
        let value = std::mem::take(&mut self.command);
        let Some(prompt) = self.snippet_prompt.as_mut() else {
            return;
        };
        let count = prompt.names.len();
        if count == 0 {
            return;
        }
        let index = prompt.index.min(count - 1);
        prompt.values[index] = value;
        prompt.index = if forward {
            (index + 1) % count
        } else {
            (index + count - 1) % count
        };
        self.command = prompt.values[prompt.index].clone();
        let name = prompt.current_name().to_owned();
        self.status_message = format!("fill {{{name}}}");
    }

    fn submit_snippet_prompt(&mut self) {
        let value = std::mem::take(&mut self.command);
        let Some(prompt) = self.snippet_prompt.as_mut() else {
            return;
        };
        let index = prompt.index.min(prompt.names.len().saturating_sub(1));
        if let Some(slot) = prompt.values.get_mut(index) {
            *slot = value;
        }
        if prompt.index + 1 < prompt.names.len() {
            prompt.index += 1;
            self.command = prompt.values[prompt.index].clone();
            let next = prompt.current_name().to_owned();
            self.status_message = format!("fill {{{next}}}");
            return;
        }
        if let Some(prompt) = self.snippet_prompt.take() {
            let mut body = prompt.template;
            for (name, value) in prompt.names.iter().zip(prompt.values.iter()) {
                body = body.replace(&format!("{{{name}}}"), value);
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

    fn theme_by_name(&self, name: &str) -> pgx_ui::theme::Theme {
        if name.eq_ignore_ascii_case("custom") {
            self.custom_theme.clone().unwrap_or_default()
        } else {
            pgx_ui::theme::Theme::builtin(name)
        }
    }

    /// Apply one of the three complete design directions and persist all of
    /// its preset fields. Individual settings stay adjustable afterward.
    fn apply_design(&mut self, name: &str) {
        let Some(design) = pgx_ui::design::get(name) else {
            self.status_message = format!(
                "unknown design: {name} (available: {})",
                pgx_ui::design::names()
            );
            self.dirty = true;
            return;
        };
        self.apply_design_preset(design, true);
        self.status_message = format!("design: {} — {}", design.name, design.summary);
        self.persist_settings();
        self.dirty = true;
    }

    fn apply_design_preset(&mut self, design: &pgx_ui::design::Design, change_mode: bool) {
        self.theme = design.theme();
        self.theme_name = design.name.into();
        design.apply_layout(&mut self.layout);
        self.grid.zebra = design.zebra;
        self.grid.show_rownums = design.row_numbers;
        self.casual_editing = design.casual;
        if change_mode && !self.casual_editing {
            self.editor.set_mode(EditorMode::Normal);
        }
    }

    /// Preview a design direction inside the picker without persisting it.
    fn preview_design(&mut self, design: &pgx_ui::design::Design) {
        self.apply_design_preset(design, false);
        self.status_message = format!("preview design: {} — {}", design.name, design.summary);
        self.dirty = true;
    }

    fn restore_design_preview(&mut self, original: DesignPreviewOriginal) {
        self.theme = original.theme;
        self.theme_name = original.theme_name;
        self.layout.tree_width = original.tree_width;
        self.layout.editor_height = original.editor_height;
        self.layout.maximized = original.maximized;
        self.layout.compact = original.compact;
        self.grid.zebra = original.zebra;
        self.grid.show_rownums = original.show_rownums;
        self.casual_editing = original.casual_editing;
        self.status_message = "design preview cancelled".into();
        self.dirty = true;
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
        if !crate::guard::is_explain(&sql) {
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
        for (column, raw_value) in parse_row_assignments(rest) {
            if column.is_empty() {
                continue;
            }
            columns.push(quote_identifier(&column));
            if raw_value.eq_ignore_ascii_case("NULL") && !raw_value.starts_with('"') {
                values.push("NULL".to_owned());
            } else {
                let value = if raw_value.starts_with('"')
                    && raw_value.ends_with('"')
                    && raw_value.len() >= 2
                {
                    raw_value[1..raw_value.len() - 1]
                        .replace("\\\"", "\"")
                        .replace("\\n", "\n")
                } else {
                    raw_value
                };
                values.push(sql_literal(&value));
            }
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
                let total = self.editor.buffer.len_chars();
                let mut start = head;
                while start > 0 && self.editor.buffer.char_at(start - 1) != Some(';') {
                    start -= 1;
                }
                let mut end = head;
                while end < total && self.editor.buffer.char_at(end) != Some(';') {
                    end += 1;
                }
                let statement = self.editor.buffer.slice(start, end);
                let aliases = context::aliases(&statement);
                if let Some((_, relation)) = aliases.iter().find(|(alias, _)| *alias == *base) {
                    let relation = normalize_relation(&self.catalog, relation);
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
            return "type value · Tab/Shift-Tab field · Enter next · Esc cancel";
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
                            "hjkl move · v range · y/Y copy · Enter inspect · s sort · x expand · f freeze · F filter · r rows · / search · e edit · I insert · O dup"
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
                let table = normalize_relation(&self.catalog, wizard.table.trim());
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
        self.streaming_result = false;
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
                expanded: self.expanded_mode,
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
        self.expanded_mode = snapshot.expanded;
        self.grid.expanded = snapshot.expanded;
        self.clamp_history();
    }

    /// Execute a `:` command line. Unknown commands report instead of
    /// silently doing nothing.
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

/// Parse `column=value` assignments from `:insert-row`; values may be double
/// quoted with backslash escapes, or `NULL` for SQL NULL.
fn parse_row_assignments(input: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let key_start = i;
        while i < chars.len() && chars[i] != '=' && !chars[i].is_whitespace() {
            i += 1;
        }
        let key: String = chars[key_start..i].iter().collect();
        if i >= chars.len() || chars[i] != '=' {
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            continue;
        }
        i += 1;
        let mut value = String::new();
        if i < chars.len() && chars[i] == '"' {
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let next = chars[i + 1];
                    match next {
                        'n' => value.push('\n'),
                        't' => value.push('\t'),
                        other => value.push(other),
                    }
                    i += 2;
                } else if chars[i] == '"' {
                    i += 1;
                    break;
                } else {
                    value.push(chars[i]);
                    i += 1;
                }
            }
            value = format!("\"{}\"", value);
        } else {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            value = chars[start..i].iter().collect();
        }
        if !key.is_empty() {
            out.push((key, value));
        }
    }
    out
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

fn txn_label(raw: &str) -> String {
    match raw {
        "Idle" | "idle" => "idle".into(),
        "InTransaction" | "in transaction" => "in transaction".into(),
        "Failed" | "failed" => "failed".into(),
        other => other.to_owned(),
    }
}

/// `users` or `public.users` → `public.users` when the catalog can resolve
/// the unqualified name.
fn normalize_relation(catalog: &pgx_db::completion::CatalogSnapshot, relation: &str) -> String {
    catalog.resolve_relation(relation)
}

fn to_candidate(item: pgx_db::completion::CompletionItem) -> pgx_ui::completion::Candidate {
    pgx_ui::completion::Candidate {
        label: item.label,
        detail: item.kind.suffix().to_owned(),
    }
}

mod browse_dispatch;
mod commands;
mod dialogs_dispatch;
mod editor;
mod events;
mod grid_dispatch;
mod pickers;
#[cfg(test)]
mod tests;
mod workspace_dispatch;
