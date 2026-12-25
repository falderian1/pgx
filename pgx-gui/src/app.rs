//! Fieldnote GUI application state, layout, pages and dialogs.

use crate::{
    config::{GuiConfig, GuiSession, GuiSessionTab},
    detail::{self, DetailDoc},
    guard,
    results::{self, GridAction, GridUiState},
    schema_tree::{self, TreeRow},
    theme,
    worker::{self, GuiEvent},
};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Margin, RichText, Stroke,
};
use pgx_db::{
    catalog::{CatalogNode, NodeKind},
    completion::{CatalogSnapshot, CompletionItem, CompletionKind, keyword_items},
    config::ConnectionConfig,
    connections::{Connections, SavedConnection},
    exec::DbConnection,
    export::{self, Format},
    history::{History, HistoryEntry, mask_secrets},
    macros::Macros,
    meta::Vars,
    result::ResultSet,
    schema_graph::SchemaGraph,
    snippets::Snippets,
    splitter,
};
use pgx_edit::{
    context::{self, Context},
    format::format_sql,
    highlight::{TokenKind, lex},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    runtime::Runtime,
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
    task::JoinHandle,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Query,
    History,
    Snippets,
    Pinned,
    Connections,
    Schema,
    Settings,
    Macros,
}

impl Page {
    const ALL: [Page; 8] = [
        Page::Query,
        Page::History,
        Page::Snippets,
        Page::Macros,
        Page::Pinned,
        Page::Connections,
        Page::Schema,
        Page::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Page::Query => "Query",
            Page::History => "History",
            Page::Snippets => "Snippets",
            Page::Pinned => "Pinned",
            Page::Connections => "Connections",
            Page::Schema => "Schema",
            Page::Settings => "Settings",
            Page::Macros => "Macros",
        }
    }
}

static NEXT_TAB_ID: AtomicU64 = AtomicU64::new(1);

fn fresh_tab_id() -> u64 {
    NEXT_TAB_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SqlTab {
    id: u64,
    name: String,
    sql: String,
    saved_sql: String,
    cursor: usize,
    selection: Option<(usize, usize)>,
    path: Option<String>,
}

impl SqlTab {
    fn named(name: &str) -> Self {
        Self {
            id: fresh_tab_id(),
            name: name.to_owned(),
            sql: String::new(),
            saved_sql: String::new(),
            cursor: 0,
            selection: None,
            path: None,
        }
    }

    fn from_text(name: &str, sql: &str) -> Self {
        Self {
            id: fresh_tab_id(),
            name: name.to_owned(),
            sql: sql.to_owned(),
            saved_sql: sql.to_owned(),
            cursor: sql.chars().count(),
            selection: None,
            path: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileDialogKind {
    Open,
    RunFile,
    SaveAs,
    SchemaSvg,
    SchemaText,
    ThemeImport,
}

struct FileDialog {
    kind: FileDialogKind,
    path: String,
}

struct ExportDialog {
    format: Format,
    path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CopyMode {
    Import,
    Export,
}

#[derive(Debug, Clone)]
struct CopyWizard {
    mode: CopyMode,
    format: Format,
    path: String,
    table: String,
    columns: String,
    preview: Vec<String>,
}

impl Default for CopyWizard {
    fn default() -> Self {
        Self {
            mode: CopyMode::Import,
            format: Format::Csv,
            path: String::new(),
            table: String::new(),
            columns: String::new(),
            preview: Vec::new(),
        }
    }
}

impl CopyWizard {
    fn refresh_preview(&mut self) {
        self.preview.clear();
        match self.mode {
            CopyMode::Import => {
                if self.path.trim().is_empty() {
                    self.preview.push("path required to preview mapping".into());
                    return;
                }
                match std::fs::File::open(self.path.trim()) {
                    Ok(file) => {
                        use std::io::Read;
                        let mut text = String::new();
                        let _ = file.take(4096).read_to_string(&mut text);
                        let delimiter = if self.format == Format::Tsv {
                            '\t'
                        } else {
                            ','
                        };
                        let lines: Vec<&str> = text.lines().take(4).collect();
                        if let Some(header) = lines.first() {
                            let columns: Vec<String> = header
                                .split(delimiter)
                                .map(|col| col.trim().trim_matches('"').to_owned())
                                .collect();
                            let mapping = if self.columns.trim().is_empty() {
                                format!("{} → table columns (auto)", columns.join(", "))
                            } else {
                                self.columns.clone()
                            };
                            self.preview.push(format!("mapping: {mapping}"));
                            for row in lines.iter().skip(1) {
                                self.preview.push(format!(
                                    "row: {}",
                                    row.chars().take(64).collect::<String>()
                                ));
                            }
                        } else {
                            self.preview.push("file is empty".into());
                        }
                    }
                    Err(error) => self.preview.push(format!("preview failed: {error}")),
                }
            }
            CopyMode::Export => {
                self.preview
                    .push("exports the active result set in the selected format".into());
            }
        }
    }
}

#[derive(Default)]
struct SnippetForm {
    editing: Option<String>,
    name: String,
    body: String,
    description: String,
}

#[derive(Default)]
struct MacroForm {
    editing: Option<String>,
    name: String,
    body: String,
    description: String,
}

#[derive(Clone, Default)]
struct ConnectionFormState {
    original: Option<String>,
    name: String,
    url: String,
}

#[derive(Clone)]
struct PinnedResult {
    name: String,
    sets: Vec<ResultSet>,
    sql: Option<String>,
}

struct CellEdit {
    row: usize,
    col: usize,
    table: String,
    column: String,
    key_column: String,
    key_value: String,
    value: String,
}

struct InsertRowState {
    table: String,
    columns: Vec<String>,
    values: Vec<String>,
}

struct PagerState {
    title: String,
    text: String,
    query: String,
}

#[derive(Clone)]
struct SnippetPrompt {
    template: String,
    names: Vec<String>,
    values: Vec<String>,
    mode: SnippetPromptMode,
    snippet_name: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SnippetPromptMode {
    Insert,
    Run,
}

struct SchemaDiffDialog {
    left: String,
    right: String,
    running: bool,
}

struct KeymapEditor {
    selected: usize,
    capturing: bool,
    message: String,
    conflict: Option<String>,
}

struct MacroRecording {
    name: String,
    body: Vec<String>,
}

#[derive(Clone)]
struct PlanEntry {
    label: String,
    sql: String,
    text: String,
    at: u64,
}

struct FindState {
    open: bool,
    query: String,
    replacement: String,
    case_sensitive: bool,
}

#[derive(Default)]
struct CompletionState {
    open: bool,
    candidates: Vec<(String, String)>,
}

pub struct PgxApp {
    runtime: Runtime,
    tx: UnboundedSender<GuiEvent>,
    rx: UnboundedReceiver<GuiEvent>,
    url_input: String,
    saved: Connections,
    connections_path: Option<PathBuf>,
    show_connect_form: bool,
    connection: Option<DbConnection>,
    connection_config: Option<ConnectionConfig>,
    connection_identity: String,
    connection_label: String,
    connection_lost: bool,
    connecting: bool,
    running: bool,
    status: String,
    sql: String,
    editor_selection: Option<(usize, usize)>,
    editor_cursor: usize,
    vars: Vars,
    results: Vec<ResultSet>,
    active_result: usize,
    result_elapsed_ms: u128,
    result_sql: String,
    error: Option<String>,
    txn: String,
    grid: GridUiState,
    page: Page,
    schemas: Vec<CatalogNode>,
    children: HashMap<String, Vec<CatalogNode>>,
    expanded: HashSet<String>,
    loaded: HashSet<String>,
    loading: HashSet<String>,
    tree_selected: Option<String>,
    schema_filter: String,
    detail_text: Option<String>,
    detail_loading: bool,
    catalog_nodes: Vec<CatalogNode>,
    catalog: CatalogSnapshot,
    schema_graph: SchemaGraph,
    graph_loading: bool,
    graph_loaded: bool,
    history: History,
    history_path: Option<PathBuf>,
    history_filter: String,
    history_scope_all: bool,
    snippets: Snippets,
    snippets_path: Option<PathBuf>,
    snippet_form: SnippetForm,
    macros: Macros,
    macros_path: Option<PathBuf>,
    macro_form: MacroForm,
    config: GuiConfig,
    tabs: Vec<SqlTab>,
    active_tab: usize,
    dialog: Option<FileDialog>,
    export_dialog: Option<ExportDialog>,
    copy_wizard: Option<CopyWizard>,
    pager: Option<PagerState>,
    inspect: Option<(usize, usize, String)>,
    cell_edit: Option<CellEdit>,
    insert_row: Option<InsertRowState>,
    data_edits: Vec<String>,
    pre_edit_results: Option<Vec<ResultSet>>,
    pending_clear_edits: bool,
    pending_confirm: Option<(String, String)>,
    pinned: Vec<PinnedResult>,
    connections_form: Option<ConnectionFormState>,
    notifications: Vec<(String, String)>,
    notifications_open: bool,
    notify_input: String,
    notify_task: Option<JoinHandle<()>>,
    help_open: bool,
    palette_open: bool,
    palette_query: String,
    palette_selected: usize,
    edit_modal: Option<String>,
    completion: CompletionState,
    watch: Option<(u32, Instant)>,
    last_run_sql: Option<String>,
    grid_config_key: Option<String>,
    find: FindState,
    snippet_prompt: Option<SnippetPrompt>,
    macro_recording: Option<MacroRecording>,
    macro_record_prompt: Option<String>,
    theme_gallery: bool,
    keymap_editor: Option<KeymapEditor>,
    schema_diff: Option<SchemaDiffDialog>,
    schema_pan: egui::Vec2,
    schema_zoom: f32,
    schema_selected: Option<usize>,
    schema_graph_filter: String,
    saved_plans: Vec<PlanEntry>,
    plan_view: bool,
    plan_compare: Option<String>,
    help_tab: usize,
    help_query: String,
}

const GUI_ACTIONS: &[(&str, &str, &str)] = &[
    ("run", "Run statement or selection", "Ctrl+Enter"),
    ("run_all", "Run whole buffer", "Ctrl+F5"),
    ("palette", "Command palette", "Ctrl+P"),
    ("help", "Help", "F1"),
    ("format", "Format SQL", "Ctrl+Shift+F"),
    ("find", "Find / replace", "Ctrl+F"),
    ("save", "Save SQL file", "Ctrl+S"),
];

fn default_binding(id: &str) -> &'static str {
    GUI_ACTIONS
        .iter()
        .find(|(action, _, _)| *action == id)
        .map_or("", |(_, _, default)| default)
}

fn parse_binding(text: &str) -> Option<(egui::Modifiers, egui::Key)> {
    let parts: Vec<&str> = text
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let (last, modifiers) = parts.split_last()?;
    let mut mods = egui::Modifiers::NONE;
    for part in modifiers {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" => mods |= egui::Modifiers::COMMAND,
            "shift" => mods |= egui::Modifiers::SHIFT,
            "alt" | "option" => mods |= egui::Modifiers::ALT,
            _ => return None,
        }
    }
    let key = egui::Key::from_name(last)?;
    Some((mods, key))
}

fn binding_from_event(event: &egui::Event) -> Option<String> {
    let egui::Event::Key {
        key,
        pressed: true,
        modifiers,
        repeat: false,
        ..
    } = event
    else {
        return None;
    };
    if matches!(
        key,
        egui::Key::ControlLeft
            | egui::Key::ControlRight
            | egui::Key::ShiftLeft
            | egui::Key::ShiftRight
            | egui::Key::AltLeft
            | egui::Key::AltRight
            | egui::Key::SuperLeft
            | egui::Key::SuperRight
    ) {
        return None;
    }
    let mut parts = Vec::new();
    if modifiers.command || modifiers.ctrl {
        parts.push("Ctrl".to_owned());
    }
    if modifiers.shift {
        parts.push("Shift".to_owned());
    }
    if modifiers.alt {
        parts.push("Alt".to_owned());
    }
    let name = key.name();
    parts.push(match name {
        "Enter" => "Enter".to_owned(),
        "Escape" => "Escape".to_owned(),
        "Space" => "Space".to_owned(),
        other => other.to_owned(),
    });
    Some(parts.join("+"))
}

impl PgxApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::new_with_ctx(&cc.egui_ctx)
    }

    pub fn new_with_ctx(ctx: &egui::Context) -> Self {
        let config = GuiConfig::load();
        theme::clear_custom_palette();
        if config.theme == "imported"
            && let Some(text) = config.custom_theme.as_deref()
        {
            let _ = theme::import_scheme(ctx, text);
        } else {
            theme::apply(ctx, &config.theme);
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let (tx, rx) = mpsc::unbounded_channel();
        let connections_path = Connections::default_path();
        let saved = connections_path
            .as_ref()
            .map(|path| Connections::load(path))
            .unwrap_or_default();
        let history_path = History::default_path();
        let history = history_path.as_ref().map(History::load).unwrap_or_default();
        let snippets_path = Snippets::default_path();
        let snippets = snippets_path
            .as_ref()
            .map(Snippets::load)
            .unwrap_or_default();
        let macros_path = Macros::default_path();
        let macros = macros_path
            .as_ref()
            .map(|path| Macros::load(path))
            .unwrap_or_default();

        let mut url_input = String::new();
        let mut startup: Option<ConnectionConfig> = None;
        let mut status = "enter a connection URL or choose a saved connection".to_owned();
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(arg) = args.iter().find(|arg| !arg.starts_with('-')) {
            url_input = arg.clone();
            match ConnectionConfig::from_url(arg) {
                Ok(config) => startup = Some(config),
                Err(error) => status = format!("invalid URL: {}", error.message()),
            }
        } else if let Ok(url) = std::env::var("DATABASE_URL")
            && !url.trim().is_empty()
        {
            url_input = url.clone();
            match ConnectionConfig::from_url(&url) {
                Ok(config) => startup = Some(config),
                Err(error) => status = format!("invalid DATABASE_URL: {}", error.message()),
            }
        } else if std::env::var_os("PGHOST").is_some()
            || std::env::var_os("PGDATABASE").is_some()
            || std::env::var_os("PGUSER").is_some()
        {
            match ConnectionConfig::from_env_checked() {
                Ok(config) => {
                    url_input = config.masked();
                    startup = Some(config);
                }
                Err(error) => status = format!("invalid PG* env: {}", error.message()),
            }
        }

        let mut grid = GridUiState::default();
        grid.row_numbers = config.row_numbers;
        grid.zebra = config.zebra;

        let sql = "SELECT 1;".to_owned();
        let mut app = Self {
            runtime,
            tx,
            rx,
            url_input,
            saved,
            connections_path,
            show_connect_form: true,
            connection: None,
            connection_config: None,
            connection_identity: "not connected".into(),
            connection_label: "not connected".into(),
            connection_lost: false,
            connecting: false,
            running: false,
            status,
            tabs: vec![SqlTab::from_text("query.sql", &sql)],
            active_tab: 0,
            sql,
            editor_selection: None,
            editor_cursor: 0,
            vars: Vars::default(),
            results: Vec::new(),
            active_result: 0,
            result_elapsed_ms: 0,
            result_sql: String::new(),
            error: None,
            txn: "idle".into(),
            grid,
            page: Page::Query,
            schemas: Vec::new(),
            children: HashMap::new(),
            expanded: HashSet::new(),
            loaded: HashSet::new(),
            loading: HashSet::new(),
            tree_selected: None,
            schema_filter: String::new(),
            detail_text: None,
            detail_loading: false,
            catalog_nodes: Vec::new(),
            catalog: CatalogSnapshot::default(),
            schema_graph: SchemaGraph::default(),
            graph_loading: false,
            graph_loaded: false,
            history,
            history_path,
            history_filter: String::new(),
            history_scope_all: false,
            snippets,
            snippets_path,
            snippet_form: SnippetForm::default(),
            macros,
            macros_path,
            macro_form: MacroForm::default(),
            config,
            dialog: None,
            export_dialog: None,
            copy_wizard: None,
            pager: None,
            inspect: None,
            cell_edit: None,
            insert_row: None,
            data_edits: Vec::new(),
            pre_edit_results: None,
            pending_clear_edits: false,
            pending_confirm: None,
            pinned: Vec::new(),
            connections_form: None,
            notifications: Vec::new(),
            notifications_open: false,
            notify_input: String::new(),
            notify_task: None,
            help_open: false,
            palette_open: false,
            palette_query: String::new(),
            palette_selected: 0,
            edit_modal: None,
            completion: CompletionState::default(),
            watch: None,
            last_run_sql: None,
            grid_config_key: None,
            find: FindState {
                open: false,
                query: String::new(),
                replacement: String::new(),
                case_sensitive: false,
            },
            snippet_prompt: None,
            macro_recording: None,
            macro_record_prompt: None,
            theme_gallery: false,
            keymap_editor: None,
            schema_diff: None,
            schema_pan: egui::Vec2::ZERO,
            schema_zoom: 1.0,
            schema_selected: None,
            schema_graph_filter: String::new(),
            saved_plans: Vec::new(),
            plan_view: false,
            plan_compare: None,
            help_tab: 0,
            help_query: String::new(),
        };
        if let Some(config) = startup {
            app.connect_config(ctx, config);
        }
        app
    }

    fn apply_design(&mut self, name: &str) {
        self.sync_tab();
        match name {
            "beacon" => {
                self.config.theme = "beacon".into();
                self.config.compact = true;
                self.config.zebra = false;
                self.grid.zebra = false;
                self.config.row_numbers = true;
                self.grid.row_numbers = true;
                self.config.wrap = false;
            }
            "atrium" => {
                self.config.theme = "atrium".into();
                self.config.compact = false;
                self.config.zebra = true;
                self.grid.zebra = true;
                self.config.row_numbers = true;
                self.grid.row_numbers = true;
                self.config.wrap = true;
            }
            "velvet" => {
                self.config.theme = "velvet".into();
                self.config.compact = false;
                self.config.zebra = false;
                self.grid.zebra = false;
                self.config.row_numbers = true;
                self.grid.row_numbers = true;
                self.config.wrap = false;
            }
            _ => {
                self.config.design = "custom".into();
                return;
            }
        }
        self.config.design = name.to_owned();
        self.status = format!("design {name} applied");
    }

    fn active_plan_text(&self) -> Option<String> {
        let set = self.results.get(self.active_result)?;
        if !set
            .columns
            .iter()
            .any(|name| name.eq_ignore_ascii_case("QUERY PLAN"))
        {
            return None;
        }
        let raw: String = set
            .rows
            .iter()
            .filter_map(|row| row.first().and_then(|cell| cell.clone()))
            .collect::<Vec<_>>()
            .join("\n");
        (!raw.trim().is_empty()).then(|| crate::explain::format_plan(&raw))
    }

    fn record_explain_plan(&mut self, sql: &str) {
        let Some(text) = self.active_plan_text() else {
            return;
        };
        let one_line: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
        let label: String = one_line.chars().take(64).collect();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        self.saved_plans.push(PlanEntry {
            label,
            sql: sql.to_owned(),
            text,
            at,
        });
        if self.saved_plans.len() > 50 {
            self.saved_plans.remove(0);
        }
    }

    fn stop_macro_recording(&mut self) {
        let Some(recording) = self.macro_recording.take() else {
            return;
        };
        if recording.body.is_empty() {
            self.status = "recording stopped — no statements captured".into();
            return;
        }
        let body = recording.body.join(";\n");
        match self
            .macros
            .upsert(&recording.name, &body, "recorded in pgx-gui")
        {
            Ok(()) => {
                if let Some(path) = self.macros_path.as_ref() {
                    let _ = self.macros.save_to_path(path);
                }
                self.macro_form = MacroForm {
                    editing: Some(recording.name.clone()),
                    name: recording.name.clone(),
                    body,
                    description: "recorded in pgx-gui".into(),
                };
                self.status = format!(
                    "recorded macro {} ({} statements)",
                    recording.name,
                    recording.body.len()
                );
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn persist_session(&mut self) {
        if self.connection_identity == "not connected" {
            return;
        }
        self.sync_tab();
        let session = GuiSession {
            tabs: self
                .tabs
                .iter()
                .map(|tab| GuiSessionTab {
                    name: tab.name.clone(),
                    sql: tab.sql.clone(),
                    saved_sql: tab.saved_sql.clone(),
                    cursor: tab.cursor,
                    path: tab.path.clone(),
                })
                .collect(),
            active_tab: self.active_tab,
            last_sql: self.sql.clone(),
            history_selected: 0,
        };
        self.config
            .sessions
            .insert(self.connection_identity.clone(), session);
        let _ = self.config.save();
    }

    fn restore_session(&mut self, identity: &str) -> bool {
        let Some(session) = self.config.sessions.get(identity).cloned() else {
            return false;
        };
        if session.tabs.is_empty() {
            return false;
        }
        self.tabs = session
            .tabs
            .into_iter()
            .map(|tab| SqlTab {
                id: fresh_tab_id(),
                name: tab.name,
                sql: tab.sql.clone(),
                saved_sql: tab.saved_sql,
                cursor: tab.cursor,
                selection: None,
                path: tab.path,
            })
            .collect();
        self.active_tab = session.active_tab.min(self.tabs.len() - 1);
        self.load_tab(self.active_tab);
        if !session.last_sql.is_empty() {
            self.last_run_sql = Some(session.last_sql);
        }
        true
    }

    fn connect_config(&mut self, ctx: &egui::Context, config: ConnectionConfig) {
        self.persist_session();
        if self.connecting {
            return;
        }
        let read_only = self.config.read_only;
        self.connecting = true;
        self.error = None;
        self.status = format!("connecting to {}...", config.masked());
        worker::spawn_connect(&self.runtime, ctx, self.tx.clone(), config, read_only);
    }

    fn connect_url(&mut self, ctx: &egui::Context, raw: &str) {
        let raw = raw.trim();
        if raw.is_empty() {
            self.error = Some("connection URL is required".into());
            return;
        }
        match ConnectionConfig::from_url(raw) {
            Ok(config) => self.connect_config(ctx, config),
            Err(error) => {
                self.error = Some(format!("invalid URL: {}", error.message()));
                self.status = "connect failed".into();
            }
        }
    }

    fn rebuild_catalog(&mut self) {
        let mut nodes = self.catalog_nodes.clone();
        for list in self.children.values() {
            nodes.extend(list.iter().cloned());
        }
        self.catalog = CatalogSnapshot::from_nodes(&nodes);
    }

    fn record_history(
        &mut self,
        sql: &str,
        elapsed_ms: u128,
        success: bool,
        error: Option<String>,
        rows: Option<usize>,
    ) {
        let entry = HistoryEntry {
            sql: mask_secrets(sql),
            connection: self.connection_identity.clone(),
            at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0),
            duration_ms: elapsed_ms as u64,
            success,
            error: error.map(|message| mask_secrets(&message)),
            rows,
            pinned: false,
        };
        self.history.record(entry.clone());
        if let Some(path) = self.history_path.as_ref() {
            History::append(path, &entry);
        }
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                GuiEvent::Connected { result, config } => {
                    self.connecting = false;
                    match result {
                        Ok(connection) => {
                            self.connection_label = config.masked();
                            self.connection_identity = config.identity();
                            self.restore_session(&self.connection_identity.clone());
                            if self.config.theme == "imported" {
                                theme::apply(ctx, "imported");
                            } else {
                                theme::apply(ctx, &self.config.theme);
                            }
                            self.connection_config = Some(config.clone());
                            self.connection = Some(connection.clone());
                            self.connection_lost = false;
                            self.status = format!("connected to {}", self.connection_label);
                            self.error = None;
                            self.show_connect_form = false;
                            if let Err(error) = self.config.save() {
                                self.error = Some(format!("config save failed: {error}"));
                            }
                            self.children.clear();
                            self.loaded.clear();
                            self.loading.clear();
                            self.expanded.clear();
                            self.tree_selected = None;
                            self.detail_text = None;
                            self.catalog_nodes.clear();
                            self.catalog = CatalogSnapshot::default();
                            self.schema_graph = SchemaGraph::default();
                            self.graph_loaded = false;
                            worker::spawn_schemas(
                                &self.runtime,
                                ctx,
                                self.tx.clone(),
                                connection.clone(),
                            );
                            worker::spawn_catalog(&self.runtime, ctx, self.tx.clone(), connection);
                        }
                        Err(error) => {
                            self.error = Some(error.clone());
                            self.status = format!("connect failed: {error}");
                        }
                    }
                }
                GuiEvent::ConnTest { name, ok, message } => {
                    self.status = if ok {
                        format!("connection {name}: ok · {message}")
                    } else {
                        format!("connection {name}: failed · {message}")
                    };
                }
                GuiEvent::Schemas { result } => match result {
                    Ok(nodes) => {
                        self.schemas = nodes;
                        self.status = "schema loaded".into();
                    }
                    Err(error) => {
                        self.error = Some(format!("schema load failed: {error}"));
                    }
                },
                GuiEvent::Catalog { result } => {
                    if let Ok(nodes) = result {
                        self.catalog_nodes = nodes;
                        self.rebuild_catalog();
                        if self.expanded.is_empty() {
                            let best = self
                                .schemas
                                .iter()
                                .map(|schema| {
                                    let prefix = format!("{}.", schema.id);
                                    let tables = self
                                        .catalog_nodes
                                        .iter()
                                        .filter(|node| {
                                            node.id.starts_with(&prefix)
                                                && matches!(
                                                    node.kind,
                                                    NodeKind::Table
                                                        | NodeKind::View
                                                        | NodeKind::MatView
                                                )
                                        })
                                        .count();
                                    (schema.clone(), tables)
                                })
                                .filter(|(_, tables)| *tables > 0)
                                .max_by_key(|(_, tables)| *tables);
                            if let Some((schema, _)) = best {
                                self.toggle_tree(ctx, schema);
                            }
                        }
                    }
                }
                GuiEvent::Graph { result } => {
                    self.graph_loading = false;
                    match result {
                        Ok(graph) => {
                            self.schema_graph = graph;
                            self.graph_loaded = true;
                            self.status = format!(
                                "schema graph · {} tables · {} relations",
                                self.schema_graph.tables.len(),
                                self.schema_graph.edges.len()
                            );
                        }
                        Err(error) => {
                            self.graph_loaded = true;
                            self.error = Some(format!("schema graph failed: {error}"));
                        }
                    }
                }
                GuiEvent::Children { parent, result } => {
                    self.loading.remove(&parent);
                    match result {
                        Ok(mut nodes) => {
                            if self.schemas.iter().any(|schema| schema.id == parent) {
                                nodes.sort_by(|a, b| {
                                    kind_rank(&a.kind)
                                        .cmp(&kind_rank(&b.kind))
                                        .then_with(|| a.label.cmp(&b.label))
                                });
                            }
                            self.loaded.insert(parent.clone());
                            self.children.insert(parent, nodes);
                            self.rebuild_catalog();
                        }
                        Err(error) => {
                            self.error = Some(format!("load children failed: {error}"));
                        }
                    }
                }
                GuiEvent::Detail { id, result } => {
                    self.detail_loading = false;
                    match result {
                        Ok(text) => {
                            self.tree_selected = Some(id);
                            self.detail_text = Some(text);
                            self.status = "detail loaded".into();
                        }
                        Err(error) => {
                            self.error = Some(format!("detail failed: {error}"));
                        }
                    }
                }
                GuiEvent::Notification { channel, payload } => {
                    self.notifications.push((channel, payload));
                    self.status = format!(
                        "notification on {}",
                        self.notifications
                            .last()
                            .map(|n| n.0.as_str())
                            .unwrap_or("")
                    );
                }
                GuiEvent::CopyDone { ok, message } => {
                    self.status = if ok {
                        message.clone()
                    } else {
                        format!("copy failed: {message}")
                    };
                    self.error = (!ok).then_some(message);
                }
                GuiEvent::SchemaDiff { result } => {
                    if let Some(dialog) = self.schema_diff.as_mut() {
                        dialog.running = false;
                    }
                    match result {
                        Ok(text) => {
                            self.schema_diff = None;
                            self.open_pager("schema diff", text);
                            self.status = "schema diff".into();
                        }
                        Err(error) => {
                            self.error = Some(format!("schema diff failed: {error}"));
                            self.status = "schema diff failed".into();
                        }
                    }
                }
                GuiEvent::Query {
                    result,
                    elapsed_ms,
                    txn,
                    sql,
                    vars,
                } => {
                    self.running = false;
                    self.vars = vars;
                    self.result_elapsed_ms = elapsed_ms;
                    self.result_sql = sql.clone();
                    self.txn = if txn.trim().is_empty() {
                        "idle".into()
                    } else {
                        txn.to_ascii_lowercase()
                    };
                    match result {
                        Ok(outcome) => {
                            let worker::QueryOutcome {
                                sets,
                                error: outcome_error,
                                connection_lost,
                                watch_seconds,
                                connect_request,
                                expanded,
                            } = outcome;
                            if let Some(url) = connect_request {
                                self.status = format!("reconnecting to {url}");
                                self.pending_clear_edits = false;
                                self.connect_url(ctx, &url);
                                return;
                            }
                            let succeeded = outcome_error.is_none();
                            let keep_staged_edits = self.pending_clear_edits && !succeeded;
                            if !keep_staged_edits {
                                self.results = sets;
                                self.active_result = 0;
                                self.grid.clear_for_new_results();
                                self.grid_config_key = None;
                            }
                            match expanded {
                                worker::ExpandedChange::Toggle => {
                                    self.grid.expanded = !self.grid.expanded;
                                }
                                worker::ExpandedChange::Set(value) => {
                                    self.grid.expanded = value;
                                }
                                worker::ExpandedChange::None => {}
                            }
                            self.error = outcome_error.clone();
                            if let Some(error) = &outcome_error {
                                self.record_history(
                                    &sql,
                                    elapsed_ms,
                                    false,
                                    Some(error.clone()),
                                    None,
                                );
                                self.status = format!("query failed: {error}");
                                self.pending_clear_edits = false;
                            } else {
                                let rows: usize =
                                    self.results.iter().map(|set| set.rows.len()).sum();
                                self.record_history(&sql, elapsed_ms, true, None, Some(rows));
                                self.record_explain_plan(&sql);
                                self.status = format!("query complete · {rows} rows");
                                if self.pending_clear_edits {
                                    self.data_edits.clear();
                                    self.pre_edit_results = None;
                                    self.pending_clear_edits = false;
                                }
                                if guard::is_schema_ddl(&sql) {
                                    if let Some(connection) = self.connection.clone() {
                                        worker::spawn_schemas(
                                            &self.runtime,
                                            ctx,
                                            self.tx.clone(),
                                            connection.clone(),
                                        );
                                        worker::spawn_catalog(
                                            &self.runtime,
                                            ctx,
                                            self.tx.clone(),
                                            connection.clone(),
                                        );
                                    }
                                    self.graph_loaded = false;
                                }
                            }
                            if connection_lost {
                                self.connection_lost = true;
                            } else if succeeded {
                                self.connection_lost = false;
                            }
                            self.watch = watch_seconds.map(|seconds| (seconds, Instant::now()));
                            if watch_seconds.is_none() && self.watch.is_some() {
                                // A normal query stops a previous watch.
                                self.watch = None;
                            }
                        }
                        Err(failure) => {
                            self.pending_clear_edits = false;
                            self.record_history(
                                &sql,
                                elapsed_ms,
                                false,
                                Some(failure.message.clone()),
                                None,
                            );
                            self.results.clear();
                            self.error = Some(failure.message.clone());
                            self.status = format!("query failed: {}", failure.message);
                            if failure.connection_lost {
                                self.connection_lost = true;
                            }
                        }
                    }
                }
            }
        }
    }

    fn has_open_modal(&self) -> bool {
        self.snippet_prompt.is_some()
            || self.theme_gallery
            || self.keymap_editor.is_some()
            || self.schema_diff.is_some()
            || self.plan_view
            || self.plan_compare.is_some()
            || self.pending_confirm.is_some()
            || self.inspect.is_some()
            || self.cell_edit.is_some()
            || self.insert_row.is_some()
            || self.export_dialog.is_some()
            || self.dialog.is_some()
            || self.pager.is_some()
            || self.help_open
            || self.palette_open
            || self.notifications_open
            || self.copy_wizard.is_some()
            || self.edit_modal.is_some()
    }

    fn cancel_top_modal(&mut self) {
        if self.snippet_prompt.take().is_some() {
            return;
        }
        if self.theme_gallery {
            self.theme_gallery = false;
            return;
        }
        if self.keymap_editor.take().is_some() {
            return;
        }
        if self.schema_diff.take().is_some() {
            return;
        }
        if self.insert_row.take().is_some() {
            return;
        }
        if self.plan_compare.take().is_some() {
            return;
        }
        if self.plan_view {
            self.plan_view = false;
            return;
        }
        if self.find.open {
            self.find.open = false;
            return;
        }
        if self.edit_modal.is_some() {
            let unchanged = self.edit_modal.as_deref() == Some(self.sql.as_str());
            if unchanged {
                self.edit_modal = None;
            } else {
                self.status = "buffer editor has unsaved changes — Apply or Cancel".into();
            }
            return;
        }
        if self.copy_wizard.take().is_some() {
            return;
        }
        if self.notifications_open {
            self.notifications_open = false;
            return;
        }
        if self.palette_open {
            self.palette_open = false;
            self.palette_query.clear();
            self.palette_selected = 0;
            return;
        }
        if self.help_open {
            self.help_open = false;
            return;
        }
        if self.pager.take().is_some() {
            return;
        }
        if self.dialog.take().is_some() {
            return;
        }
        if self.export_dialog.take().is_some() {
            return;
        }
        if self.cell_edit.take().is_some() {
            return;
        }
        if self.inspect.take().is_some() {
            return;
        }
        if self.pending_confirm.take().is_some() {
            return;
        }
        if self
            .connections_form
            .as_ref()
            .is_some_and(|form| form.name.trim().is_empty() && form.url.trim().is_empty())
        {
            self.connections_form = None;
        }
    }

    fn modal_windows(&mut self, ctx: &egui::Context) {
        if self.theme_gallery {
            let mut close = false;
            let mut chosen: Option<String> = None;
            let mut chosen_design: Option<String> = None;
            let mut import = false;
            egui::Modal::new(egui::Id::new("theme_gallery")).show(ctx, |ui| {
                ui.set_width(620.0);
                ui.heading("Theme gallery");
                ui.label(
                    RichText::new("Click a preset to preview it live. Saved to gui.toml.")
                        .size(11.0)
                        .color(theme::muted()),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for (id, label, dark) in theme::theme_presets() {
                        let selected = self.config.theme == *id;
                        let text = format!("{label}\n{}", if *dark { "dark" } else { "light" });
                        if ui
                            .add(
                                egui::Button::new(RichText::new(text).size(11.5))
                                    .selected(selected),
                            )
                            .clicked()
                        {
                            chosen = Some((*id).to_owned());
                        }
                    }
                });
                ui.add_space(12.0);
                ui.label(RichText::new("Design directions").strong().size(12.0));
                ui.horizontal(|ui| {
                    for (name, label) in [
                        ("beacon", "Beacon · dense console"),
                        ("atrium", "Atrium · daylight"),
                        ("velvet", "Velvet · editor-first"),
                    ] {
                        if ui
                            .selectable_label(self.config.design == name, label)
                            .clicked()
                        {
                            chosen_design = Some(name.to_owned());
                        }
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Import terminal scheme…").clicked() {
                        import = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
            if let Some(name) = chosen {
                self.config.theme = name.clone();
                theme::apply(ctx, &name);
                let _ = self.config.save();
                self.status = format!("theme set to {name}");
            }
            if let Some(name) = chosen_design {
                self.apply_design(&name);
                theme::apply(ctx, &self.config.theme);
                let _ = self.config.save();
            }
            if import {
                self.theme_gallery = false;
                self.dialog = Some(FileDialog {
                    kind: FileDialogKind::ThemeImport,
                    path: String::new(),
                });
            }
            if close {
                self.theme_gallery = false;
            }
        }

        if let Some(name) = self.macro_record_prompt.as_mut() {
            let mut start = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::new("macro_record_prompt")).show(ctx, |ui| {
                ui.set_width(400.0);
                ui.heading("Record macro");
                ui.label(
                    RichText::new("Every statement you execute until Stop is captured.")
                        .size(11.0)
                        .color(theme::muted()),
                );
                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::singleline(name)
                        .hint_text("macro name")
                        .desired_width(340.0)
                        .margin(Margin::symmetric(8, 4)),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Start", !name.trim().is_empty()).clicked() {
                        start = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
            if start {
                let name = self
                    .macro_record_prompt
                    .take()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                if !name.is_empty() {
                    self.macro_recording = Some(MacroRecording {
                        name: name.clone(),
                        body: Vec::new(),
                    });
                    self.status =
                        format!("recording macro {name} — stop from Macros or status bar");
                }
            } else if cancel {
                self.macro_record_prompt = None;
            }
        }

        if let Some(mut editor) = self.keymap_editor.take() {
            let mut close = false;
            let mut capture = false;
            let mut reset_one = false;
            let mut chosen_binding: Option<(String, String)> = None;
            if editor.capturing {
                let events = ctx.input(|input| input.events.clone());
                for event in &events {
                    if let egui::Event::Key {
                        key: egui::Key::Escape,
                        pressed: true,
                        ..
                    } = event
                    {
                        editor.capturing = false;
                        editor.message = "cancelled".into();
                        break;
                    }
                    if let Some(token) = binding_from_event(event) {
                        let current_id = GUI_ACTIONS
                            .get(editor.selected)
                            .map(|(id, _, _)| *id)
                            .unwrap_or("");
                        let conflict_id = GUI_ACTIONS.iter().find_map(|(id, _, _)| {
                            if *id == current_id {
                                return None;
                            }
                            let existing = self
                                .config
                                .keymap_overrides
                                .get(*id)
                                .filter(|keys| !keys.is_empty())
                                .map(|keys| keys.join("+"))
                                .unwrap_or_else(|| default_binding(id).to_owned());
                            (existing == token).then_some(*id)
                        });
                        if let Some(other) = conflict_id {
                            editor.conflict = Some(format!("conflict with {other}"));
                            editor.message = "press another key combo".into();
                        } else {
                            editor.capturing = false;
                            editor.conflict = None;
                            editor.message = format!("bound {current_id} to {token}");
                            chosen_binding = Some((current_id.to_owned(), token));
                        }
                        break;
                    }
                }
            }
            let current_id = GUI_ACTIONS
                .get(editor.selected)
                .map(|(id, _, _)| *id)
                .unwrap_or("");
            let bindings: Vec<String> = GUI_ACTIONS
                .iter()
                .map(|(id, _, _)| self.binding(id))
                .collect();
            let message = editor.message.clone();
            let conflict_text = editor.conflict.clone();
            let capturing = editor.capturing;
            let mut select_row: Option<usize> = None;
            let mut reset_all = false;
            egui::Window::new("Keymap editor")
                .collapsible(false)
                .resizable(false)
                .default_width(520.0)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(RichText::new(&message).size(11.0).color(theme::muted()));
                    if let Some(conflict) = &conflict_text {
                        ui.label(
                            RichText::new(format!("Conflict: {conflict}"))
                                .size(11.0)
                                .color(theme::red()),
                        );
                    }
                    ui.add_space(6.0);
                    for (index, (_, label, _)) in GUI_ACTIONS.iter().enumerate() {
                        let binding = bindings.get(index).cloned().unwrap_or_default();
                        if ui
                            .selectable_label(
                                index == editor.selected,
                                format!("{label:<32} {binding}"),
                            )
                            .clicked()
                        {
                            select_row = Some(index);
                        }
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(
                            ui,
                            if capturing {
                                "Press keys…"
                            } else {
                                "Capture"
                            },
                            !capturing,
                        )
                        .clicked()
                        {
                            capture = true;
                        }
                        if ui.button("Default").clicked() {
                            reset_one = true;
                        }
                        if ui.button("Reset all").clicked() {
                            reset_all = true;
                        }
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
            if let Some(row) = select_row {
                editor.selected = row;
                editor.conflict = None;
            }
            if let Some((id, token)) = chosen_binding {
                self.config
                    .keymap_overrides
                    .insert(id, token.split('+').map(str::to_owned).collect());
                let _ = self.config.save();
            }
            if capture {
                editor.capturing = true;
                editor.conflict = None;
                editor.message = "press key combination (Esc cancels)".into();
            }
            if reset_one {
                self.config.keymap_overrides.remove(current_id);
                let _ = self.config.save();
                editor.message = format!("restored default for {current_id}");
            }
            if reset_all {
                self.config.keymap_overrides.clear();
                let _ = self.config.save();
                editor.message = "all GUI keymaps reset".into();
            }
            if close {
                self.keymap_editor = None;
            } else {
                self.keymap_editor = Some(editor);
            }
        }

        if let Some(prompt) = self.snippet_prompt.as_mut() {
            let mut apply = false;
            let mut cancel = false;
            let count = prompt.names.len();
            egui::Modal::new(egui::Id::new("snippet_prompt")).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.heading("Snippet placeholders");
                ui.label(
                    RichText::new(&prompt.snippet_name)
                        .monospace()
                        .size(11.0)
                        .color(theme::muted()),
                );
                ui.add_space(6.0);
                for index in 0..count {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{{{}}}", prompt.names[index]))
                                .monospace()
                                .size(11.5)
                                .color(theme::blue()),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut prompt.values[index])
                                .desired_width(300.0)
                                .margin(Margin::symmetric(8, 4)),
                        );
                    });
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Apply", true).clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
            if apply {
                let prompt = self.snippet_prompt.take().expect("prompt");
                let mut body = prompt.template.clone();
                for (name, value) in prompt.names.iter().zip(prompt.values.iter()) {
                    body = body.replace(&format!("{{{name}}}"), value);
                }
                if prompt.mode == SnippetPromptMode::Run {
                    self.page = Page::Query;
                    self.submit_sql(ctx, body);
                } else {
                    insert_text_at_cursor(&mut self.sql, &mut self.editor_cursor, &body);
                    self.sync_tab();
                    self.page = Page::Query;
                    self.status = format!("inserted snippet {}", prompt.snippet_name);
                }
            } else if cancel {
                self.snippet_prompt = None;
            }
        }

        if self.schema_diff.is_some() {
            let mut close = false;
            let mut start: Option<(String, String)> = None;
            if let Some(dialog) = self.schema_diff.as_mut() {
                let running = dialog.running;
                egui::Modal::new(egui::Id::new("schema_diff")).show(ctx, |ui| {
                    ui.set_width(520.0);
                    ui.heading("Schema diff");
                    ui.label(
                        RichText::new("Compare schemas between two saved connections or URLs.")
                            .size(11.0)
                            .color(theme::muted()),
                    );
                    ui.add_space(8.0);
                    ui.label("Connection A (saved name or URL)");
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.left)
                            .hint_text("dev or postgres://…")
                            .desired_width(460.0)
                            .margin(Margin::symmetric(8, 4)),
                    );
                    ui.label("Connection B (saved name or URL)");
                    ui.add(
                        egui::TextEdit::singleline(&mut dialog.right)
                            .hint_text("prod or postgres://…")
                            .desired_width(460.0)
                            .margin(Margin::symmetric(8, 4)),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(
                            ui,
                            if running { "Comparing…" } else { "Compare" },
                            !running,
                        )
                        .clicked()
                        {
                            start = Some((
                                dialog.left.trim().to_owned(),
                                dialog.right.trim().to_owned(),
                            ));
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                });
            }
            if let Some((left, right)) = start {
                let resolve = |raw: &str| -> Result<ConnectionConfig, String> {
                    if raw.starts_with("postgres://") || raw.starts_with("postgresql://") {
                        ConnectionConfig::from_url(raw).map_err(|e| e.message())
                    } else if let Some(entry) = self.saved.get(raw) {
                        Ok(entry.to_config())
                    } else {
                        ConnectionConfig::from_url(raw).map_err(|error| {
                            format!(
                                "{raw}: not a saved connection and not a URL ({})",
                                error.message()
                            )
                        })
                    }
                };
                match (resolve(&left), resolve(&right)) {
                    (Ok(a), Ok(b)) => {
                        if let Some(dialog) = self.schema_diff.as_mut() {
                            dialog.running = true;
                        }
                        worker::spawn_schema_diff(
                            &self.runtime,
                            ctx,
                            self.tx.clone(),
                            a,
                            b,
                            left,
                            right,
                        );
                    }
                    (Err(error), _) | (_, Err(error)) => {
                        self.error = Some(format!("schema diff: {error}"));
                        if let Some(dialog) = self.schema_diff.as_mut() {
                            dialog.running = false;
                        }
                    }
                }
            }
            if close {
                self.schema_diff = None;
            }
        }

        if self.plan_view {
            let mut close = false;
            let mut open_plan: Option<String> = None;
            let mut compare = false;
            egui::Modal::new(egui::Id::new("plan_view")).show(ctx, |ui| {
                ui.set_width(560.0);
                ui.heading("EXPLAIN plan history");
                if self.saved_plans.is_empty() {
                    ui.label(
                        RichText::new("Run EXPLAIN or EXPLAIN ANALYZE to save a plan here.")
                            .size(11.5)
                            .color(theme::muted()),
                    );
                }
                egui::ScrollArea::vertical()
                    .id_salt("plan_list")
                    .max_height(260.0)
                    .show(ui, |ui| {
                        for (index, plan) in self.saved_plans.iter().enumerate().rev() {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(
                                        false,
                                        format!("{}. {}", index + 1, plan.label),
                                    )
                                    .clicked()
                                {
                                    open_plan = Some(plan.text.clone());
                                }
                                let age = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|now| now.as_secs().saturating_sub(plan.at))
                                    .unwrap_or(0);
                                ui.label(
                                    RichText::new(format!("{age}s ago · {} chars", plan.sql.len()))
                                        .size(10.0)
                                        .color(theme::faint()),
                                );
                            });
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.saved_plans.len() >= 2,
                            egui::Button::new("Compare last two"),
                        )
                        .clicked()
                    {
                        compare = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
            if let Some(text) = open_plan {
                self.open_pager("EXPLAIN plan", text);
                self.plan_view = false;
            }
            if compare {
                self.plan_view = false;
                let n = self.saved_plans.len();
                let before = self.saved_plans[n - 2].clone();
                let after = self.saved_plans[n - 1].clone();
                let mut text = format!(
                    "plan compare\n- before: {}\n+ after:  {}\n\n",
                    before.label, after.label
                );
                let old: Vec<&str> = before.text.lines().collect();
                let new: Vec<&str> = after.text.lines().collect();
                for row in 0..old.len().max(new.len()) {
                    match (old.get(row), new.get(row)) {
                        (Some(a), Some(b)) if a == b => text.push_str(&format!("  {a}\n")),
                        (Some(a), Some(b)) => {
                            text.push_str(&format!("- {a}\n+ {b}\n"));
                        }
                        (Some(a), None) => text.push_str(&format!("- {a}\n")),
                        (None, Some(b)) => text.push_str(&format!("+ {b}\n")),
                        (None, None) => {}
                    }
                }
                self.plan_compare = Some(text);
            }
            if close {
                self.plan_view = false;
            }
        }

        if let Some(text) = self.plan_compare.clone() {
            let mut close = false;
            egui::Window::new("Plan compare")
                .collapsible(false)
                .resizable(true)
                .default_width(680.0)
                .default_height(460.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::both().show(ui, |ui| {
                        for line in text.lines() {
                            let color = if line.starts_with('+') {
                                theme::teal()
                            } else if line.starts_with('-') {
                                theme::red()
                            } else {
                                theme::ink()
                            };
                            ui.label(RichText::new(line).monospace().size(11.0).color(color));
                        }
                    });
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            if close {
                self.plan_compare = None;
            }
        }

        if let Some((sql, label)) = self.pending_confirm.clone() {
            let mut confirm = false;
            let mut cancel = false;
            let label_text = label.clone();
            egui::Window::new("Confirm statement")
                .collapsible(false)
                .resizable(false)
                .default_width(430.0)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(RichText::new(label_text).strong().color(theme::amber()));
                    ui.add_space(6.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut sql.clone())
                            .code_editor()
                            .desired_rows(5)
                            .desired_width(410.0)
                            .interactive(false),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Run", true).clicked() {
                            confirm = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if confirm {
                self.pending_confirm = None;
                if !self.data_edits.is_empty()
                    && (sql.starts_with("UPDATE ") || sql.starts_with("DELETE "))
                {
                    // Distinguish staged edit commit by checking pending label.
                    if label.starts_with("commit ") {
                        self.data_edits.clear();
                    }
                }
                self.execute_sql(ctx, sql, false);
            } else if cancel {
                self.pending_confirm = None;
            }
        }

        if let Some((_row, _col, value)) = self.inspect.clone() {
            let mut close = false;
            let mut copy = false;
            egui::Modal::new(egui::Id::new("inspect_cell")).show(ctx, |ui| {
                ui.set_width(560.0);
                egui::ScrollArea::both()
                    .id_salt("inspect_scroll")
                    .max_height(320.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(RichText::new(&value).monospace().size(11.5));
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Copy").clicked() {
                        copy = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
            if copy {
                ctx.copy_text(value.clone());
            }
            if close {
                self.inspect = None;
            }
        }

        if let Some(edit) = self.cell_edit.as_mut() {
            let mut save = false;
            let mut cancel = false;
            egui::Window::new(format!("Edit {} · {}", edit.table, edit.column))
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "key {} = {} · empty value stages NULL",
                            edit.key_column, edit.key_value
                        ))
                        .monospace()
                        .size(10.5)
                        .color(theme::muted()),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut edit.value)
                            .code_editor()
                            .desired_rows(4)
                            .desired_width(380.0),
                    );
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Stage edit", true).clicked() {
                            save = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if save {
                let edit = self.cell_edit.take().expect("checked");
                self.stage_cell_edit(edit);
            } else if cancel {
                self.cell_edit = None;
            }
        }

        if let Some(insert) = self.insert_row.as_mut() {
            let mut stage = false;
            let mut cancel = false;
            egui::Window::new(format!("Insert row · {}", insert.table))
                .collapsible(false)
                .resizable(true)
                .default_width(460.0)
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("Empty value stages NULL; other values are quoted literals.")
                            .size(10.5)
                            .color(theme::muted()),
                    );
                    egui::ScrollArea::vertical()
                        .max_height(300.0)
                        .show(ui, |ui| {
                            for (index, column) in insert.columns.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [150.0, 18.0],
                                        egui::Label::new(
                                            RichText::new(column)
                                                .monospace()
                                                .size(11.0)
                                                .color(theme::ink()),
                                        ),
                                    );
                                    if let Some(value) = insert.values.get_mut(index) {
                                        ui.add(
                                            egui::TextEdit::singleline(value)
                                                .hint_text("NULL")
                                                .desired_width(250.0)
                                                .margin(Margin::symmetric(7, 3)),
                                        );
                                    }
                                });
                            }
                        });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Stage insert", true).clicked() {
                            stage = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            if stage {
                let insert = self.insert_row.take().expect("insert row");
                let columns = insert
                    .columns
                    .iter()
                    .map(|column| quote_ident(column))
                    .collect::<Vec<_>>()
                    .join(", ");
                let values = insert
                    .values
                    .iter()
                    .map(|value| {
                        if value.trim().is_empty() {
                            "NULL".to_owned()
                        } else {
                            sql_literal(value)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let sql = format!(
                    "INSERT INTO {} ({columns}) VALUES ({values})",
                    quote_table_ref(&insert.table)
                );
                if self.pre_edit_results.is_none() {
                    self.pre_edit_results = Some(self.results.clone());
                }
                self.data_edits.push(sql);
                self.status = format!(
                    "staged insert {} — commit with toolbar",
                    self.data_edits.len()
                );
            } else if cancel {
                self.insert_row = None;
            }
        }

        let mut export_request: Option<(Format, String)> = None;
        let mut copy_request: Option<Format> = None;
        let mut export_cancel = false;
        if let Some(dialog) = self.export_dialog.as_mut() {
            let mut export = false;
            let mut copy = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::new("export_results")).show(ctx, |ui| {
                ui.set_width(440.0);
                ui.label("Export results");
                ui.label("Format");
                ui.horizontal_wrapped(|ui| {
                    for format in [
                        Format::Csv,
                        Format::Tsv,
                        Format::Json,
                        Format::Ndjson,
                        Format::Markdown,
                        Format::Sql,
                    ] {
                        if ui
                            .selectable_label(dialog.format == format, format.label())
                            .clicked()
                        {
                            dialog.format = format;
                            if let Some(stem) = dialog.path.rsplit_once('.').map(|(s, _)| s) {
                                dialog.path = format!("{stem}.{}", format.extension());
                            }
                        }
                    }
                });
                ui.label("Path");
                ui.add(
                    egui::TextEdit::singleline(&mut dialog.path)
                        .desired_width(400.0)
                        .margin(Margin::symmetric(8, 4)),
                );
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "Export", true).clicked() {
                        export = true;
                    }
                    if ui.button("Copy to clipboard").clicked() {
                        copy = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
            if export {
                export_request = Some((dialog.format, dialog.path.clone()));
            }
            if copy {
                copy_request = Some(dialog.format);
            }
            export_cancel = cancel;
        }
        if let Some((format, path)) = export_request
            && let Some(set) = self.results.get(self.active_result)
        {
            match std::fs::File::create(&path)
                .map_err(|error| error.to_string())
                .and_then(|mut file| {
                    export::write_set(&mut file, set, format).map_err(|e| e.to_string())
                }) {
                Ok(()) => {
                    self.status = format!("exported {} rows to {path}", set.rows.len());
                    self.export_dialog = None;
                }
                Err(error) => self.error = Some(format!("export failed: {error}")),
            }
        }
        if let Some(format) = copy_request
            && let Some(set) = self.results.get(self.active_result)
        {
            ctx.copy_text(export::format_set(set, format));
            self.status = format!("copied as {}", format.label());
            self.export_dialog = None;
        }
        if export_cancel {
            self.export_dialog = None;
        }

        if let Some(dialog) = self.dialog.as_mut() {
            let mut confirm = false;
            let mut cancel = false;
            let title = match dialog.kind {
                FileDialogKind::Open => "Open SQL file",
                FileDialogKind::RunFile => "Open and run SQL file",
                FileDialogKind::SaveAs => "Save SQL file as",
                FileDialogKind::SchemaSvg => "Export schema SVG",
                FileDialogKind::SchemaText => "Export schema text",
                FileDialogKind::ThemeImport => "Import terminal colour scheme",
            };
            let recent = self.config.recent_files.clone();
            egui::Modal::new(egui::Id::new("file_dialog")).show(ctx, |ui| {
                ui.set_width(460.0);
                ui.label(title);
                ui.label("Path");
                ui.add(
                    egui::TextEdit::singleline(&mut dialog.path)
                        .desired_width(430.0)
                        .margin(Margin::symmetric(8, 4)),
                );
                if matches!(dialog.kind, FileDialogKind::Open | FileDialogKind::RunFile)
                    && !recent.is_empty()
                {
                    ui.label(
                        RichText::new("Recent files")
                            .size(10.5)
                            .color(theme::muted()),
                    );
                    egui::ScrollArea::vertical()
                        .max_height(120.0)
                        .show(ui, |ui| {
                            for path in &recent {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(path).monospace().size(10.0),
                                        )
                                        .frame(false),
                                    )
                                    .clicked()
                                {
                                    dialog.path = path.clone();
                                }
                            }
                        });
                }
                ui.horizontal(|ui| {
                    if theme::primary_button(ui, "OK", !dialog.path.trim().is_empty()).clicked() {
                        confirm = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
            if confirm {
                let dialog_values = self.dialog.take().expect("dialog");
                let path = dialog_values.path.trim().to_owned();
                match dialog_values.kind {
                    FileDialogKind::Open => {
                        self.open_file(&path, true);
                    }
                    FileDialogKind::RunFile => {
                        self.open_file(&path, true);
                        let sql = self.sql.clone();
                        self.submit_sql(ctx, sql);
                    }
                    FileDialogKind::SaveAs => self.write_file(Some(&path)),
                    FileDialogKind::SchemaSvg => {
                        match std::fs::write(&path, self.schema_graph.to_svg()) {
                            Ok(()) => self.status = format!("schema SVG written to {path}"),
                            Err(error) => self.error = Some(format!("export failed: {error}")),
                        }
                    }
                    FileDialogKind::SchemaText => {
                        match std::fs::write(&path, self.schema_graph.to_text()) {
                            Ok(()) => self.status = format!("schema text written to {path}"),
                            Err(error) => self.error = Some(format!("export failed: {error}")),
                        }
                    }
                    FileDialogKind::ThemeImport => match std::fs::read_to_string(&path) {
                        Ok(text) => match theme::import_scheme(ctx, &text) {
                            Ok(label) => {
                                self.config.theme = "imported".into();
                                self.config.custom_theme = Some(text);
                                let _ = self.config.save();
                                self.status = format!("theme {label} imported from {path}");
                            }
                            Err(error) => {
                                self.error = Some(format!("theme import failed: {error}"))
                            }
                        },
                        Err(error) => self.error = Some(format!("read failed: {error}")),
                    },
                }
            } else if cancel {
                self.dialog = None;
            }
        }

        if let Some(pager) = self.pager.as_mut() {
            let mut close = false;
            let lines: Vec<String> = pager
                .text
                .lines()
                .filter(|line| {
                    pager.query.trim().is_empty()
                        || line
                            .to_ascii_lowercase()
                            .contains(&pager.query.trim().to_ascii_lowercase())
                })
                .map(str::to_owned)
                .collect();
            egui::Window::new(&pager.title)
                .collapsible(false)
                .resizable(true)
                .default_width(760.0)
                .default_height(520.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut pager.query)
                                .hint_text("filter lines…")
                                .desired_width(220.0),
                        );
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                    ui.separator();
                    egui::ScrollArea::both()
                        .id_salt("pager_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for line in &lines {
                                let trimmed = line.trim_start();
                                let color = if !pager.query.trim().is_empty() {
                                    theme::blue()
                                } else if trimmed.starts_with('+') || trimmed.starts_with("+ ") {
                                    theme::teal()
                                } else if trimmed.starts_with('-') || trimmed.starts_with("- ") {
                                    theme::red()
                                } else if trimmed.starts_with('~') || line.contains("slowest") {
                                    theme::amber()
                                } else if trimmed.starts_with("EXPLAIN plan")
                                    || trimmed.starts_with("schema diff")
                                    || trimmed.starts_with("plan compare")
                                    || trimmed.starts_with("compare ")
                                {
                                    theme::blue()
                                } else {
                                    theme::ink()
                                };
                                ui.label(RichText::new(line).monospace().size(11.0).color(color));
                            }
                        });
                });
            if close {
                self.pager = None;
            }
        }

        if self.help_open {
            let mut close = false;
            let tabs = ["Keys", "Commands", "Schema", "Cheat"];
            let key_rows: Vec<(String, String)> = vec![
                (
                    self.binding("run"),
                    "Run selection or current statement".into(),
                ),
                (self.binding("run_all"), "Run whole buffer".into()),
                (self.binding("palette"), "Command palette".into()),
                (self.binding("format"), "Format SQL".into()),
                (self.binding("find"), "Find / replace in editor".into()),
                (self.binding("save"), "Save SQL file".into()),
                (self.binding("help"), "Open this help".into()),
                ("Esc".into(), "Close overlay / cancel prompt".into()),
            ];
            let command_rows: Vec<(&str, &str)> = vec![
                (
                    "Ctrl+Enter / F5",
                    "run statement or selection / whole buffer",
                ),
                (":format", "format active SQL buffer"),
                (
                    ":\\d family, \\l, \\c, \\i, \\o, \\pset, \\watch, \\copy",
                    "native psql meta commands",
                ),
                (
                    "Schema diff…",
                    "compare two connections from palette or Schema page",
                ),
                ("EXPLAIN plans…", "plan history and comparison from palette"),
                (
                    "Theme gallery…",
                    "switch theme, design presets, import scheme",
                ),
                ("Edit keymap…", "rebind GUI actions with conflict detection"),
            ];
            let schema_rows: Vec<(&str, &str)> = vec![
                (
                    "Schema page",
                    "interactive graph with FK edges, pan, zoom and filter",
                ),
                (
                    "Schema tree",
                    "lazy catalog tree with filter and detail inspector",
                ),
                ("Export SVG / text", "shareable schema diagram snapshots"),
                (
                    "Schema diff…",
                    "compare tables, columns, indexes and constraints",
                ),
            ];
            let cheat_rows: Vec<(&str, &str)> = vec![
                (
                    "Results",
                    "click cell · drag range · header click sorts · drag edge resizes",
                ),
                (
                    "Columns",
                    "Columns menu hides / freezes / unfreezes columns",
                ),
                (
                    "Context menu",
                    "copy cell/row/selection, inspect, edit, delete, duplicate",
                ),
                (
                    "Pager",
                    "filter lines with green + / red - diff highlighting",
                ),
            ];
            egui::Window::new("pgx help")
                .collapsible(false)
                .resizable(true)
                .default_width(680.0)
                .default_height(520.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for (index, tab) in tabs.iter().enumerate() {
                            if ui.selectable_label(self.help_tab == index, *tab).clicked() {
                                self.help_tab = index;
                            }
                        }
                        ui.separator();
                        ui.add(
                            egui::TextEdit::singleline(&mut self.help_query)
                                .hint_text("Search help…")
                                .desired_width(200.0),
                        );
                    });
                    ui.separator();
                    let needle = self.help_query.trim().to_ascii_lowercase();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        let mut render_rows = |rows: Vec<(String, String)>| {
                            for (keys, description) in rows {
                                if !needle.is_empty()
                                    && !keys.to_ascii_lowercase().contains(&needle)
                                    && !description.to_ascii_lowercase().contains(&needle)
                                {
                                    continue;
                                }
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [160.0, 18.0],
                                        egui::Label::new(
                                            RichText::new(keys)
                                                .monospace()
                                                .size(11.0)
                                                .color(theme::blue()),
                                        ),
                                    );
                                    ui.label(
                                        RichText::new(description).size(11.5).color(theme::ink()),
                                    );
                                });
                            }
                        };
                        match self.help_tab {
                            0 => render_rows(key_rows),
                            1 => render_rows(
                                command_rows
                                    .iter()
                                    .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                                    .collect(),
                            ),
                            2 => render_rows(
                                schema_rows
                                    .iter()
                                    .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                                    .collect(),
                            ),
                            _ => render_rows(
                                cheat_rows
                                    .iter()
                                    .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
                                    .collect(),
                            ),
                        }
                    });
                    ui.separator();
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            if close {
                self.help_open = false;
            }
        }

        if self.palette_open {
            let actions: Vec<(&str, &str, &str)> = vec![
                ("Run statement or selection", "run", "Ctrl+Enter"),
                ("Run whole buffer", "run_all", "Ctrl+F5"),
                ("Cancel running query", "cancel", ""),
                ("New query tab", "new_tab", ""),
                ("Close current tab", "close_tab", ""),
                ("Open SQL file…", "open", ""),
                ("Save SQL file", "save", ""),
                ("Save SQL file as…", "save_as", ""),
                ("Format SQL", "format", "Ctrl+Shift+F"),
                ("Export results…", "export", ""),
                ("Copy wizard…", "copy_wizard", ""),
                ("Open text pager", "pager", ""),
                ("Pin result", "pin", ""),
                ("Compare with pinned", "compare", ""),
                ("Lineage", "lineage", ""),
                ("Toggle expanded rows", "expanded", ""),
                ("Refresh schema", "refresh", ""),
                ("Open schema graph", "schema", ""),
                ("Go to History", "history", "page"),
                ("Go to Snippets", "snippets", "page"),
                ("Go to Macros", "macros", "page"),
                ("Go to Pinned", "pinned", "page"),
                ("Go to Connections", "connections", "page"),
                ("Go to Settings", "settings", "page"),
                ("Find / replace in editor", "find", "Ctrl+F"),
                ("Theme gallery…", "theme_gallery", ""),
                ("Edit keymap…", "keymap_editor", ""),
                ("Schema diff…", "schema_diff", ""),
                ("EXPLAIN plans…", "plans", ""),
                ("Help", "help", "F1"),
            ];
            let needle = self.palette_query.trim().to_ascii_lowercase();
            let mut entries: Vec<(String, String, String)> = Vec::new();
            if !needle.is_empty() {
                let mut tables: Vec<&CatalogNode> = self
                    .catalog_nodes
                    .iter()
                    .filter(|node| {
                        matches!(
                            node.kind,
                            NodeKind::Table | NodeKind::View | NodeKind::MatView
                        )
                    })
                    .filter(|node| {
                        let schema = node.parent.as_deref().unwrap_or("public");
                        let qualified = format!("{schema}.{}", node.label).to_ascii_lowercase();
                        qualified.contains(&needle)
                            || node.label.to_ascii_lowercase().contains(&needle)
                    })
                    .collect();
                tables.sort_by(|a, b| a.id.cmp(&b.id));
                for node in tables.into_iter().take(40) {
                    let schema = node.parent.as_deref().unwrap_or("public");
                    entries.push((
                        format!("Open rows from {}.{}", schema, node.label),
                        format!("table:{}", node.id),
                        "table".to_owned(),
                    ));
                }
            }
            for (label, command, hint) in &actions {
                if needle.is_empty() || label.to_ascii_lowercase().contains(&needle) {
                    entries.push((
                        (*label).to_owned(),
                        (*command).to_owned(),
                        (*hint).to_owned(),
                    ));
                }
            }
            if self.palette_selected >= entries.len() {
                self.palette_selected = entries.len().saturating_sub(1);
            }
            let down = ctx
                .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
            let up =
                ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
            let enter =
                ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            if !entries.is_empty() {
                if down {
                    self.palette_selected = (self.palette_selected + 1).min(entries.len() - 1);
                }
                if up {
                    self.palette_selected = self.palette_selected.saturating_sub(1);
                }
            }
            let mut chosen: Option<String> = if enter {
                entries
                    .get(self.palette_selected)
                    .map(|(_, command, _)| command.clone())
            } else {
                None
            };
            let close = false;
            let area = egui::Modal::default_area(egui::Id::new("command_palette"))
                .anchor(Align2::CENTER_TOP, [0.0, 74.0]);
            let response = egui::Modal::new(egui::Id::new("command_palette"))
                .area(area)
                .backdrop_color(egui::Color32::from_black_alpha(140))
                .frame(modal_frame())
                .show(ctx, |ui| {
                    ui.set_width(600.0);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
                    egui::Frame::new()
                        .fill(theme::canvas())
                        .stroke(Stroke::new(1.0, theme::line()))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(RichText::new("⌕").size(17.0).color(theme::blue()));
                                let input = ui.add(
                                    egui::TextEdit::singleline(&mut self.palette_query)
                                        .id(egui::Id::new("palette_input"))
                                        .frame(egui::Frame::NONE)
                                        .hint_text("Search commands and tables…")
                                        .desired_width(470.0)
                                        .font(FontId::new(15.0, egui::FontFamily::Proportional)),
                                );
                                if !input.has_focus() {
                                    input.request_focus();
                                }
                                egui::Frame::new()
                                    .fill(theme::panel_hi())
                                    .stroke(Stroke::new(1.0, theme::line()))
                                    .corner_radius(CornerRadius::same(3))
                                    .inner_margin(Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("Esc")
                                                .monospace()
                                                .size(10.0)
                                                .color(theme::muted()),
                                        );
                                    });
                            });
                        });
                    ui.add_space(2.0);
                    if entries.is_empty() {
                        ui.add_space(18.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("No matching commands or tables")
                                    .size(12.5)
                                    .color(theme::muted()),
                            );
                            ui.label(
                                RichText::new(
                                    "Try a table name or an action like run, export, schema",
                                )
                                .size(11.0)
                                .color(theme::faint()),
                            );
                        });
                        ui.add_space(18.0);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("palette_list")
                            .max_height(360.0)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (index, (label, command, hint)) in entries.iter().enumerate() {
                                    let selected = index == self.palette_selected;
                                    let (rect, row) = ui.allocate_exact_size(
                                        egui::vec2(ui.available_width(), 33.0),
                                        egui::Sense::click(),
                                    );
                                    let hovered = row.hovered();
                                    let fill = if selected {
                                        theme::blue_soft()
                                    } else if hovered {
                                        theme::panel_hi()
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    let painter = ui.painter();
                                    painter.rect_filled(rect, CornerRadius::same(5), fill);
                                    if selected {
                                        painter.rect_filled(
                                            egui::Rect::from_min_size(
                                                egui::pos2(rect.left(), rect.top() + 6.0),
                                                egui::vec2(2.0, rect.height() - 12.0),
                                            ),
                                            CornerRadius::same(1),
                                            theme::blue(),
                                        );
                                    }
                                    painter.text(
                                        egui::pos2(rect.left() + 12.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        label,
                                        FontId::new(13.0, egui::FontFamily::Proportional),
                                        theme::ink(),
                                    );
                                    if !hint.is_empty() {
                                        painter.text(
                                            egui::pos2(rect.right() - 10.0, rect.center().y),
                                            Align2::RIGHT_CENTER,
                                            hint,
                                            FontId::new(10.5, egui::FontFamily::Monospace),
                                            theme::faint(),
                                        );
                                    }
                                    if row.clicked() {
                                        chosen = Some(command.clone());
                                    }
                                    if selected {
                                        row.scroll_to_me(Some(Align::Center));
                                    }
                                }
                            });
                    }
                    ui.add_space(2.0);
                    let (line, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(line, 0.0, theme::line_soft());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.label(
                            RichText::new("↑↓ navigate")
                                .monospace()
                                .size(10.0)
                                .color(theme::faint()),
                        );
                        ui.label(
                            RichText::new("Enter run")
                                .monospace()
                                .size(10.0)
                                .color(theme::faint()),
                        );
                        ui.label(
                            RichText::new("Esc close")
                                .monospace()
                                .size(10.0)
                                .color(theme::faint()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new("Type to search tables")
                                    .monospace()
                                    .size(10.0)
                                    .color(theme::faint()),
                            );
                        });
                    });
                });
            if let Some(command) = chosen.take() {
                self.palette_open = false;
                self.palette_query.clear();
                self.palette_selected = 0;
                self.run_palette_command(&command, ctx);
            } else if close || response.should_close() {
                self.palette_open = false;
                self.palette_query.clear();
                self.palette_selected = 0;
            }
        }

        if self.notifications_open {
            let mut close = false;
            let mut listen = false;
            let mut clear = false;
            egui::Window::new("Notifications")
                .collapsible(false)
                .resizable(true)
                .default_width(420.0)
                .default_height(320.0)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("LISTEN on channels (comma separated)")
                            .size(10.5)
                            .color(theme::muted()),
                    );
                    egui::ScrollArea::vertical()
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for (channel, payload) in &self.notifications {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{channel}: {payload}"))
                                            .monospace()
                                            .size(10.5),
                                    )
                                    .wrap(),
                                );
                            }
                            if self.notifications.is_empty() {
                                ui.label(RichText::new("No notifications").weak());
                            }
                        });
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.notify_input)
                                .hint_text("channel1, channel2")
                                .desired_width(220.0),
                        );
                        if ui.button("Listen").clicked() {
                            listen = true;
                        }
                        if ui.button("Clear").clicked() {
                            clear = true;
                        }
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
            if listen {
                self.start_listen(ctx);
            }
            if clear {
                self.notifications.clear();
            }
            if close {
                self.notifications_open = false;
            }
        }

        if self.copy_wizard.is_some() {
            let mut changed = false;
            let mut run_import = false;
            let mut run_export = false;
            let mut close = false;
            if let Some(wizard) = self.copy_wizard.as_mut() {
                egui::Modal::new(egui::Id::new("copy_wizard")).show(ctx, |ui| {
                    ui.set_width(600.0);
                    ui.label(RichText::new("Copy wizard").strong());
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_value(&mut wizard.mode, CopyMode::Import, "Import")
                            .clicked()
                        {
                            changed = true;
                        }
                        if ui
                            .selectable_value(&mut wizard.mode, CopyMode::Export, "Export")
                            .clicked()
                        {
                            changed = true;
                        }
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Format");
                        egui::ComboBox::from_id_salt("copy_wizard_format")
                            .selected_text(wizard.format.label())
                            .show_ui(ui, |ui| {
                                for format in [
                                    Format::Csv,
                                    Format::Tsv,
                                    Format::Json,
                                    Format::Ndjson,
                                    Format::Markdown,
                                    Format::Sql,
                                ] {
                                    if ui
                                        .selectable_value(
                                            &mut wizard.format,
                                            format,
                                            format.label(),
                                        )
                                        .clicked()
                                    {
                                        changed = true;
                                    }
                                }
                            });
                        if matches!(wizard.mode, CopyMode::Export) && wizard.path.is_empty() {
                            wizard.path = format!("export.{}", wizard.format.extension());
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("File");
                        changed |= ui
                            .add(
                                egui::TextEdit::singleline(&mut wizard.path)
                                    .hint_text("path/to/file")
                                    .desired_width(360.0),
                            )
                            .changed();
                    });
                    if matches!(wizard.mode, CopyMode::Import) {
                        ui.horizontal(|ui| {
                            ui.label("Table");
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(&mut wizard.table)
                                        .hint_text("schema.table")
                                        .desired_width(220.0),
                                )
                                .changed();
                            ui.label("Columns");
                            changed |= ui
                                .add(
                                    egui::TextEdit::singleline(&mut wizard.columns)
                                        .hint_text("optional mapping")
                                        .desired_width(220.0),
                                )
                                .changed();
                        });
                    }
                    ui.separator();
                    ui.label(
                        RichText::new(if matches!(wizard.mode, CopyMode::Import) {
                            "import preview"
                        } else {
                            "export preview"
                        })
                        .size(11.0)
                        .color(theme::muted()),
                    );
                    egui::ScrollArea::vertical()
                        .id_salt("copy_wizard_preview")
                        .max_height(150.0)
                        .show(ui, |ui| {
                            if wizard.preview.is_empty() {
                                ui.label(RichText::new("no preview yet").weak());
                            }
                            for line in &wizard.preview {
                                ui.label(RichText::new(line).monospace().size(10.5));
                            }
                        });
                    ui.separator();
                    ui.horizontal(|ui| {
                        let ready = !wizard.path.trim().is_empty()
                            && (matches!(wizard.mode, CopyMode::Export)
                                || !wizard.table.trim().is_empty());
                        let action_label = if matches!(wizard.mode, CopyMode::Import) {
                            "Import"
                        } else {
                            "Export"
                        };
                        if theme::primary_button(ui, action_label, ready).clicked() {
                            if matches!(wizard.mode, CopyMode::Import) {
                                run_import = true;
                            } else {
                                run_export = true;
                            }
                        }
                        if ui.button("Refresh preview").clicked() {
                            wizard.refresh_preview();
                        }
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });
            }
            if changed && let Some(wizard) = self.copy_wizard.as_mut() {
                wizard.refresh_preview();
            }
            if run_import {
                let Some(wizard) = self.copy_wizard.take() else {
                    return;
                };
                let Some(connection) = self.connection.clone() else {
                    self.error = Some("not connected".into());
                    self.copy_wizard = Some(wizard);
                    return;
                };
                let table = wizard.table.trim().to_owned();
                let path = std::path::PathBuf::from(wizard.path.trim());
                let columns: Vec<String> = wizard
                    .columns
                    .split(',')
                    .map(|value| value.trim().to_owned())
                    .filter(|value| !value.is_empty())
                    .collect();
                self.status = format!("importing {path:?} into {table}...");
                worker::spawn_copy_import(
                    &self.runtime,
                    ctx,
                    self.tx.clone(),
                    connection,
                    table,
                    path.to_string_lossy().into_owned(),
                    wizard.format,
                    columns,
                );
                self.copy_wizard = Some(wizard);
            } else if run_export {
                let Some(wizard) = self.copy_wizard.take() else {
                    return;
                };
                let path = std::path::PathBuf::from(wizard.path.trim());
                if let Some(set) = self.results.get(self.active_result) {
                    match std::fs::File::create(&path)
                        .map_err(|error| error.to_string())
                        .and_then(|mut file| {
                            export::write_set(&mut file, set, wizard.format)
                                .map_err(|error| error.to_string())
                        }) {
                        Ok(()) => {
                            self.status =
                                format!("exported {} rows to {}", set.rows.len(), path.display());
                            self.copy_wizard = None;
                        }
                        Err(error) => {
                            self.error = Some(format!("export failed: {error}"));
                            self.copy_wizard = Some(wizard);
                        }
                    }
                } else {
                    self.error = Some("nothing to export".into());
                    self.copy_wizard = Some(wizard);
                }
            } else if close {
                self.copy_wizard = None;
            }
        }

        if self.edit_modal.is_some() {
            let mut apply = false;
            let mut cancel = false;
            if let Some(text) = self.edit_modal.as_mut() {
                egui::Modal::new(egui::Id::new("edit_modal")).show(ctx, |ui| {
                    ui.set_width(680.0);
                    ui.label(RichText::new("Edit buffer (\\e)").strong());
                    ui.add(
                        egui::TextEdit::multiline(text)
                            .code_editor()
                            .desired_width(640.0)
                            .desired_rows(18),
                    );
                    ui.horizontal(|ui| {
                        if theme::primary_button(ui, "Apply", true).clicked() {
                            apply = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            }
            if apply {
                if let Some(text) = self.edit_modal.take() {
                    self.sql = text;
                    self.sync_tab();
                }
            } else if cancel {
                self.edit_modal = None;
            }
        }
    }

    fn run_palette_command(&mut self, command: &str, ctx: &egui::Context) {
        match command {
            "run" => self.run_query(ctx, false),
            "run_all" => self.run_query(ctx, true),
            "cancel" => {
                if let Some(connection) = &self.connection {
                    connection.cancel();
                }
                self.status = "cancelling...".into();
            }
            "new_tab" => self.new_tab(),
            "close_tab" => self.close_tab(),
            "open" => {
                self.dialog = Some(FileDialog {
                    kind: FileDialogKind::Open,
                    path: String::new(),
                })
            }
            "save" => self.write_file(None),
            "save_as" => {
                let path = self
                    .tabs
                    .get(self.active_tab)
                    .and_then(|tab| tab.path.clone())
                    .unwrap_or_else(|| "query.sql".into());
                self.dialog = Some(FileDialog {
                    kind: FileDialogKind::SaveAs,
                    path,
                });
            }
            "format" => self.format_editor(),
            "export" => {
                if self.results.get(self.active_result).is_some() {
                    self.export_dialog = Some(ExportDialog {
                        format: Format::Csv,
                        path: "export.csv".into(),
                    });
                } else {
                    self.error = Some("nothing to export".into());
                }
            }
            "pager" => {
                let text = self.results_text();
                if !text.trim().is_empty() {
                    self.open_pager("results", text);
                }
            }
            "copy_wizard" => {
                self.copy_wizard = Some(CopyWizard::default());
            }
            "pin" => self.pin_current_results(),
            "compare" => {
                if let Some(pinned) = self.pinned.last().cloned() {
                    self.compare_with_pinned(&pinned);
                } else {
                    self.error = Some("pin a result first".into());
                }
            }
            "lineage" => self.show_lineage(),
            "expanded" => {
                self.grid.expanded = !self.grid.expanded;
            }
            "refresh" => self.refresh_schemas(ctx),
            "schema" => {
                self.page = Page::Schema;
                if !self.graph_loaded {
                    self.refresh_graph(ctx);
                }
            }
            "history" => self.page = Page::History,
            "snippets" => self.page = Page::Snippets,
            "pinned" => self.page = Page::Pinned,
            "connections" => self.page = Page::Connections,
            "settings" => self.page = Page::Settings,
            "macros" => self.page = Page::Macros,
            "help" => self.help_open = true,
            "find" => self.find.open = true,
            "theme_gallery" => self.theme_gallery = true,
            "keymap_editor" => {
                self.keymap_editor = Some(KeymapEditor {
                    selected: 0,
                    capturing: false,
                    message: "select an action, press Capture, then press keys".into(),
                    conflict: None,
                });
            }
            "schema_diff" => {
                self.schema_diff = Some(SchemaDiffDialog {
                    left: String::new(),
                    right: String::new(),
                    running: false,
                });
            }
            "plans" => self.plan_view = true,
            command if command.starts_with("table:") => {
                let id = command.trim_start_matches("table:");
                if let Some((schema, table)) = id.rsplit_once('.') {
                    let sql = format!(
                        "SELECT * FROM {}.{} LIMIT 100;",
                        quote_ident(schema),
                        quote_ident(table)
                    );
                    self.page = Page::Query;
                    self.sql = sql.clone();
                    self.editor_cursor = self.sql.chars().count();
                    self.editor_selection = None;
                    self.sync_tab();
                    self.submit_sql(ctx, sql);
                }
            }
            _ => {}
        }
    }

    fn binding(&self, id: &str) -> String {
        if let Some(override_keys) = self.config.keymap_overrides.get(id)
            && !override_keys.is_empty()
        {
            return override_keys.join("+");
        }
        default_binding(id).to_owned()
    }

    fn handle_shortcuts(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut triggered: Vec<&str> = Vec::new();
        for (id, _, _) in GUI_ACTIONS {
            let binding = self.binding(id);
            let Some((mods, key)) = parse_binding(&binding) else {
                continue;
            };
            if ui.input_mut(|input| input.consume_key(mods, key)) {
                triggered.push(id);
            }
        }
        for id in triggered {
            match id {
                "run" => self.run_query(ctx, false),
                "run_all" => self.run_query(ctx, true),
                "palette" => {
                    self.palette_open = true;
                    self.palette_query.clear();
                    self.palette_selected = 0;
                }
                "help" => self.help_open = true,
                "format" => self.format_editor(),
                "find" => self.find.open = true,
                "save" => self.write_file(None),
                _ => {}
            }
        }
        let text_focused = ctx.memory(|memory| memory.focused().is_some());
        let esc = !text_focused
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if esc {
            self.completion.open = false;
            self.cancel_top_modal();
        }
    }

    fn find_next_match(&mut self) {
        let query = self.find.query.clone();
        if query.is_empty() {
            return;
        }
        let haystack = if self.find.case_sensitive {
            self.sql.clone()
        } else {
            self.sql.to_lowercase()
        };
        let needle = if self.find.case_sensitive {
            query
        } else {
            query.to_lowercase()
        };
        let chars: Vec<char> = self.sql.chars().collect();
        let start_char = self.editor_cursor.min(chars.len());
        let start_byte: usize = chars[..start_char].iter().map(|c| c.len_utf8()).sum();
        let found = haystack
            .get(start_byte..)
            .and_then(|rest| rest.find(&needle))
            .map(|offset| start_byte + offset)
            .or_else(|| haystack.find(&needle));
        if let Some(byte) = found {
            let start_char = self.sql[..byte].chars().count();
            let end_char = start_char + needle.chars().count();
            self.editor_selection = Some((start_char, end_char));
            self.editor_cursor = end_char;
            self.status = format!("match at char {}", start_char + 1);
        } else {
            self.status = format!("no match for {:?}", self.find.query);
        }
    }

    fn replace_next_match(&mut self) {
        let query = self.find.query.clone();
        if query.is_empty() {
            return;
        }
        self.find_next_match();
        let Some((start, end)) = self.editor_selection else {
            return;
        };
        let chars: Vec<char> = self.sql.chars().collect();
        if start >= chars.len() || end > chars.len() {
            return;
        }
        let selected: String = chars[start..end].iter().collect();
        let matches = if self.find.case_sensitive {
            selected == query
        } else {
            selected.eq_ignore_ascii_case(&query)
        };
        if !matches {
            return;
        }
        let mut next: Vec<char> = Vec::with_capacity(chars.len());
        next.extend_from_slice(&chars[..start]);
        next.extend(self.find.replacement.chars());
        next.extend_from_slice(&chars[end..]);
        self.sql = next.into_iter().collect();
        self.editor_cursor = start + self.find.replacement.chars().count();
        self.editor_selection = None;
        self.sync_tab();
        self.status = "replaced match".into();
    }

    fn replace_all_matches(&mut self) {
        let query = self.find.query.clone();
        if query.is_empty() {
            return;
        }
        let replacement = self.find.replacement.clone();
        let before = self.sql.clone();
        if self.find.case_sensitive {
            self.sql = self.sql.replace(&query, &replacement);
        } else {
            let lower = self.sql.to_lowercase();
            let needle = query.to_lowercase();
            let mut out = String::new();
            let mut cursor = 0usize;
            while let Some(offset) = lower[cursor..].find(&needle) {
                let start = cursor + offset;
                let end = start + needle.len();
                out.push_str(&before[cursor..start]);
                out.push_str(&replacement);
                cursor = end;
            }
            out.push_str(&before[cursor..]);
            self.sql = out;
        }
        let count = before.matches(&query).count();
        if self.sql != before {
            self.sync_tab();
            self.status = format!("replaced {count} occurrence(s)");
        } else {
            self.status = format!("no match for {:?}", self.find.query);
        }
    }

    fn sync_tab(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.active_tab) {
            tab.sql = self.sql.clone();
            tab.cursor = self.editor_cursor;
            tab.selection = self.editor_selection;
        }
    }

    fn load_tab(&mut self, index: usize) {
        if let Some(tab) = self.tabs.get(index).cloned() {
            self.active_tab = index;
            self.sql = tab.sql;
            self.editor_cursor = tab.cursor.min(self.sql.chars().count());
            self.editor_selection = tab.selection;
            self.completion.open = false;
        }
    }

    fn new_tab(&mut self) {
        self.sync_tab();
        let index = self.tabs.len();
        self.tabs
            .push(SqlTab::named(&format!("buffer {}", index + 1)));
        self.load_tab(index);
    }

    fn switch_tab(&mut self, index: usize) {
        if index < self.tabs.len() && index != self.active_tab {
            self.sync_tab();
            self.load_tab(index);
        }
    }

    fn close_tab(&mut self) {
        self.close_tab_at(self.active_tab);
    }

    fn close_tab_at(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        self.sync_tab();
        if self.tabs.len() <= 1 {
            self.tabs[0] = SqlTab::named("query.sql");
            self.load_tab(0);
            return;
        }
        self.tabs.remove(index);
        if index < self.active_tab {
            self.active_tab -= 1;
        }
        let target = self.active_tab.min(self.tabs.len() - 1);
        self.load_tab(target);
    }

    fn remember_recent_file(&mut self, path: &str) {
        self.config.remember_file(path);
    }

    fn open_file(&mut self, path: &str, new_tab: bool) -> bool {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let name = Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(path)
                    .to_owned();
                if new_tab {
                    self.sync_tab();
                    let tab = SqlTab {
                        id: fresh_tab_id(),
                        name,
                        sql: text.clone(),
                        saved_sql: text.clone(),
                        cursor: 0,
                        selection: None,
                        path: Some(path.to_owned()),
                    };
                    self.tabs.push(tab);
                    let index = self.tabs.len() - 1;
                    self.active_tab = index;
                } else if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.name = name;
                    tab.path = Some(path.to_owned());
                    tab.saved_sql = text.clone();
                }
                self.sql = text;
                self.editor_cursor = 0;
                self.editor_selection = None;
                self.completion.open = false;
                self.remember_recent_file(path);
                self.status = format!("opened {path}");
                true
            }
            Err(error) => {
                self.error = Some(format!("open failed: {error}"));
                self.status = "open failed".into();
                false
            }
        }
    }

    fn write_file(&mut self, path: Option<&str>) {
        let target = path.map(str::to_owned).or_else(|| {
            self.tabs
                .get(self.active_tab)
                .and_then(|tab| tab.path.clone())
        });
        let Some(target) = target else {
            self.dialog = Some(FileDialog {
                kind: FileDialogKind::SaveAs,
                path: String::new(),
            });
            return;
        };
        match std::fs::write(&target, &self.sql) {
            Ok(()) => {
                let name = Path::new(&target)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&target)
                    .to_owned();
                if let Some(tab) = self.tabs.get_mut(self.active_tab) {
                    tab.name = name;
                    tab.path = Some(target.clone());
                    tab.saved_sql = self.sql.clone();
                }
                self.remember_recent_file(&target);
                self.status = format!("wrote {target}");
            }
            Err(error) => {
                self.error = Some(format!("write failed: {error}"));
                self.status = "write failed".into();
            }
        }
    }

    fn format_editor(&mut self) {
        let formatted = format_sql(&self.sql);
        if formatted == self.sql {
            self.status = "already formatted".into();
        } else {
            self.sql = formatted;
            self.sync_tab();
            self.status = "formatted SQL".into();
        }
    }

    fn pick_sql(&self, whole: bool) -> String {
        let selection = self.editor_selection;
        pick_sql_text(&self.sql, selection, self.editor_cursor, whole)
    }

    fn run_query(&mut self, ctx: &egui::Context, whole: bool) {
        let sql = self.pick_sql(whole);
        self.submit_sql(ctx, sql);
    }

    fn submit_sql(&mut self, ctx: &egui::Context, sql: String) {
        if self.running {
            self.status = "query already running".into();
            return;
        }
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            self.error = Some("nothing to run".into());
            return;
        }
        if trimmed == "\\e" || trimmed == "\\edit" {
            self.edit_modal = Some(self.sql.clone());
            return;
        }
        if trimmed.starts_with("\\copy") {
            let Some(connection) = self.connection.clone() else {
                self.error = Some("not connected".into());
                return;
            };
            self.status = "copy running...".into();
            worker::spawn_copy(&self.runtime, ctx, self.tx.clone(), connection, sql);
            return;
        }
        if self.config.read_only && guard::is_write(&sql) {
            self.error = Some("read-only: write rejected".into());
            self.status = "read-only: write rejected".into();
            return;
        }
        if self.config.confirm_dangerous
            && let Some(danger) = guard::classify(&sql)
        {
            self.pending_confirm = Some((sql, danger.label().to_owned()));
            return;
        }
        self.execute_sql(ctx, sql, false);
    }

    fn execute_sql(&mut self, ctx: &egui::Context, sql: String, keep_watch: bool) {
        let Some(connection) = self.connection.clone() else {
            self.error = Some("not connected".into());
            return;
        };
        let Some(config) = self.connection_config.clone() else {
            self.error = Some("not connected".into());
            return;
        };
        if self.config.read_only && guard::is_write(&sql) {
            self.error = Some("read-only: write rejected".into());
            self.status = "read-only: write rejected".into();
            return;
        }
        self.running = true;
        self.error = None;
        self.status = "running...".into();
        if !keep_watch {
            self.watch = None;
        }
        self.last_run_sql = Some(sql.clone());
        if let Some(recording) = self.macro_recording.as_mut() {
            recording.body.push(sql.clone());
        }
        self.persist_session();
        worker::spawn_query(
            &self.runtime,
            ctx,
            self.tx.clone(),
            connection,
            config,
            sql,
            self.vars.clone(),
        );
    }

    fn refresh_completion(&mut self) {
        self.completion.candidates.clear();
        if !self.config.autocomplete {
            self.completion.open = false;
            return;
        }
        let chars: Vec<char> = self.sql.chars().collect();
        let cursor = self.editor_cursor.min(chars.len());
        let before: String = chars[..cursor].iter().collect();
        let prefix = trailing_prefix(&before);
        let context = context::classify(&before);
        let relation_filter = |kind: CompletionKind| {
            matches!(
                kind,
                CompletionKind::Table
                    | CompletionKind::View
                    | CompletionKind::MatView
                    | CompletionKind::Schema
            )
        };
        let general_filter = |kind: CompletionKind| {
            !matches!(kind, CompletionKind::Keyword | CompletionKind::Column)
        };
        let mut candidates: Vec<(String, String)> = Vec::new();
        let push_items = |items: Vec<CompletionItem>, out: &mut Vec<(String, String)>| {
            for item in items {
                out.push((item.label, item.kind.suffix().to_owned()));
            }
        };
        match context {
            Context::SchemaQualified(base) => {
                let aliases = context::aliases(&before);
                if let Some((_, relation)) = aliases.iter().find(|(alias, _)| *alias == base) {
                    let relation = relation.trim_matches('"');
                    let relation = relation.rsplit('.').next().unwrap_or(relation);
                    let qualified = if relation.contains('.') {
                        relation.to_owned()
                    } else {
                        format!("public.{relation}")
                    };
                    let mut items = self.catalog.columns_of(relation);
                    if items.is_empty() {
                        items = self.catalog.columns_of(&qualified);
                    }
                    push_items(items, &mut candidates);
                } else {
                    push_items(self.catalog.schema_items(&base), &mut candidates);
                }
            }
            Context::Relation => {
                push_items(
                    self.catalog
                        .items()
                        .iter()
                        .filter(|item| relation_filter(item.kind))
                        .cloned()
                        .collect(),
                    &mut candidates,
                );
            }
            Context::General => {
                push_items(
                    self.catalog
                        .items()
                        .iter()
                        .filter(|item| general_filter(item.kind))
                        .cloned()
                        .collect(),
                    &mut candidates,
                );
                push_items(keyword_items(), &mut candidates);
            }
        }
        let needle = prefix.to_ascii_lowercase();
        candidates.retain(|(label, _)| {
            needle.is_empty() || label.to_ascii_lowercase().starts_with(&needle)
        });
        candidates.sort_by_key(|item| item.0.to_ascii_lowercase());
        candidates.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
        candidates.truncate(10);
        self.completion.candidates = candidates;
        self.completion.open = !self.completion.candidates.is_empty();
    }

    fn accept_completion(&mut self, label: &str) {
        let chars: Vec<char> = self.sql.chars().collect();
        let cursor = self.editor_cursor.min(chars.len());
        let prefix_len = trailing_prefix(&chars[..cursor].iter().collect::<String>())
            .chars()
            .count();
        let start = cursor.saturating_sub(prefix_len);
        let mut next: Vec<char> = Vec::with_capacity(chars.len() + label.len());
        next.extend_from_slice(&chars[..start]);
        next.extend(label.chars());
        next.extend_from_slice(&chars[cursor..]);
        self.sql = next.into_iter().collect();
        self.editor_cursor = start + label.chars().count();
        self.editor_selection = None;
        self.completion.open = false;
        self.sync_tab();
    }

    fn refresh_schemas(&mut self, ctx: &egui::Context) {
        let Some(connection) = self.connection.clone() else {
            self.error = Some("not connected".into());
            return;
        };
        worker::spawn_schemas(&self.runtime, ctx, self.tx.clone(), connection.clone());
        worker::spawn_catalog(&self.runtime, ctx, self.tx.clone(), connection);
    }

    fn refresh_graph(&mut self, ctx: &egui::Context) {
        let Some(connection) = self.connection.clone() else {
            self.error = Some("not connected".into());
            return;
        };
        if self.graph_loading {
            return;
        }
        self.graph_loading = true;
        self.status = "loading schema graph...".into();
        worker::spawn_graph(&self.runtime, ctx, self.tx.clone(), connection);
    }

    fn toggle_tree(&mut self, ctx: &egui::Context, node: CatalogNode) {
        if self.expanded.contains(&node.id) {
            self.expanded.remove(&node.id);
            return;
        }
        self.expanded.insert(node.id.clone());
        if self.loaded.contains(&node.id) || self.loading.contains(&node.id) {
            return;
        }
        let Some(connection) = self.connection.clone() else {
            return;
        };
        self.loading.insert(node.id.clone());
        worker::spawn_children(&self.runtime, ctx, self.tx.clone(), connection, node);
    }

    fn request_detail(&mut self, ctx: &egui::Context, node: CatalogNode) {
        self.tree_selected = Some(node.id.clone());
        self.detail_text = None;
        let Some(connection) = self.connection.clone() else {
            return;
        };
        self.detail_loading = true;
        worker::spawn_detail(&self.runtime, ctx, self.tx.clone(), connection, node);
    }

    fn open_pager(&mut self, title: &str, text: String) {
        self.pager = Some(PagerState {
            title: title.to_owned(),
            text,
            query: String::new(),
        });
    }

    fn results_text(&self) -> String {
        let mut out = String::new();
        for (index, set) in self.results.iter().enumerate() {
            if self.results.len() > 1 {
                out.push_str(&format!("-- result {}/{}\n", index + 1, self.results.len()));
            }
            if set.columns.is_empty() {
                out.push_str(if set.command_tag.trim().is_empty() {
                    "OK"
                } else {
                    set.command_tag.as_str()
                });
                out.push('\n');
            } else {
                out.push_str(&set.columns.join(" | "));
                out.push('\n');
                for row in &set.rows {
                    out.push_str(
                        &row.iter()
                            .map(|cell| cell.clone().unwrap_or_else(|| "NULL".into()))
                            .collect::<Vec<_>>()
                            .join(" | "),
                    );
                    out.push('\n');
                }
            }
            out.push('\n');
        }
        out
    }

    fn stage_cell_edit(&mut self, edit: CellEdit) {
        if self.config.read_only {
            self.error = Some("read-only: write rejected".into());
            return;
        }
        let sql = format!(
            "UPDATE {} SET {} = {} WHERE {} = {}",
            quote_table_ref(&edit.table),
            quote_ident(&edit.column),
            if edit.value.is_empty() {
                "NULL".into()
            } else {
                sql_literal(&edit.value)
            },
            quote_ident(&edit.key_column),
            sql_literal(&edit.key_value),
        );
        if self.pre_edit_results.is_none() {
            self.pre_edit_results = Some(self.results.clone());
        }
        if let Some(set) = self.results.get_mut(self.active_result)
            && let Some(row) = set.rows.get_mut(edit.row)
            && let Some(cell) = row.get_mut(edit.col)
        {
            *cell = if edit.value.is_empty() {
                None
            } else {
                Some(edit.value.clone())
            };
        }
        self.grid.invalidate_widths();
        self.data_edits.push(sql);
        self.status = format!(
            "staged edit {} — commit with the toolbar button",
            self.data_edits.len()
        );
    }

    fn stage_row_delete(&mut self, row: usize) {
        if self.config.read_only {
            self.error = Some("read-only: write rejected".into());
            return;
        }
        let Some(table) = infer_table(&self.result_sql) else {
            self.error = Some("cannot infer table — run SELECT ... FROM table".into());
            return;
        };
        let Some(set) = self.results.get(self.active_result) else {
            return;
        };
        let Some(key_column) = set.columns.first().cloned() else {
            return;
        };
        let Some(row_data) = set.rows.get(row) else {
            return;
        };
        let Some(key_value) = row_data.first().and_then(|cell| cell.clone()) else {
            self.error = Some("cannot delete: key value is NULL".into());
            return;
        };
        let sql = format!(
            "DELETE FROM {} WHERE {} = {}",
            quote_table_ref(&table),
            quote_ident(&key_column),
            sql_literal(&key_value)
        );
        if self.pre_edit_results.is_none() {
            self.pre_edit_results = Some(self.results.clone());
        }
        self.data_edits.push(sql);
        if let Some(set) = self.results.get_mut(self.active_result) {
            if row < set.rows.len() {
                set.rows.remove(row);
            }
            self.grid.selected_cell = None;
        }
        self.grid.invalidate_widths();
        self.status = format!(
            "staged delete {} — commit with toolbar",
            self.data_edits.len()
        );
    }

    fn commit_edits(&mut self) {
        if self.data_edits.is_empty() {
            return;
        }
        let sql = format!("{};", self.data_edits.join(";\n"));
        if self.config.read_only {
            self.error = Some("read-only: write rejected".into());
            return;
        }
        self.pending_confirm = Some((
            sql,
            format!("commit {} staged edit(s)", self.data_edits.len()),
        ));
    }

    fn rollback_edits(&mut self) {
        if let Some(snapshot) = self.pre_edit_results.take() {
            self.results = snapshot;
        }
        self.data_edits.clear();
        self.grid.selected_cell = None;
        self.grid.invalidate_widths();
        self.status = "staged edits discarded".into();
    }

    fn compare_with_pinned(&mut self, pinned: &PinnedResult) {
        let current = self.results_text();
        let previous = format_sets_text(&pinned.sets);
        let old_lines: Vec<&str> = previous.lines().collect();
        let new_lines: Vec<&str> = current.lines().collect();
        let mut text = format!("compare  pinned: {}  |  current\n\n", pinned.name);
        let short = |line: &str| -> String {
            if line.chars().count() <= 54 {
                line.to_owned()
            } else {
                format!("{}…", line.chars().take(53).collect::<String>())
            }
        };
        let mut different = false;
        text.push_str(&format!(
            "{:<56} │ current\n",
            format!("pinned ({})", pinned.name)
        ));
        text.push_str(&format!("{:-<56}-┼{:-<54}\n", "", ""));
        for index in 0..old_lines.len().max(new_lines.len()) {
            match (old_lines.get(index), new_lines.get(index)) {
                (Some(a), Some(b)) if a == b => {
                    text.push_str(&format!("  {:<56} │\n", short(a)));
                }
                (Some(a), Some(b)) => {
                    different = true;
                    text.push_str(&format!("- {:<56} │ + {}\n", short(a), short(b)));
                }
                (Some(a), None) => {
                    different = true;
                    text.push_str(&format!("- {:<56} │\n", short(a)));
                }
                (None, Some(b)) => {
                    different = true;
                    text.push_str(&format!("  {:<56} │ + {}\n", "", short(b)));
                }
                (None, None) => {}
            }
        }
        if !different {
            text.push_str("\nresults are identical\n");
        } else {
            text.push_str("\n- pinned only   + current only   (green/+ current, red/- pinned)\n");
        }
        self.open_pager("compare results", text);
    }

    fn show_lineage(&mut self) {
        let sql = if self.result_sql.trim().is_empty() {
            self.pick_sql(false)
        } else {
            self.result_sql.clone()
        };
        let (tables, columns) = lineage_of(&sql);
        let mut text = format!("statement:\n{}\n\ntables:\n", sql.trim());
        if tables.is_empty() {
            text.push_str("  (none)\n");
        } else {
            for table in tables {
                text.push_str(&format!("  • {table}\n"));
            }
        }
        text.push_str("\ncolumns:\n");
        if columns.is_empty() {
            text.push_str("  (none)\n");
        } else {
            for column in columns {
                text.push_str(&format!("  • {column}\n"));
            }
        }
        self.open_pager("lineage", text);
    }

    fn start_listen(&mut self, ctx: &egui::Context) {
        let Some(config) = self.connection_config.clone() else {
            self.error = Some("not connected".into());
            return;
        };
        let channels: Vec<String> = self
            .notify_input
            .split(',')
            .map(|part| part.trim().trim_matches(|ch| ch == '"' || ch == '\''))
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect();
        if channels.is_empty() {
            self.error = Some("enter channel name(s) to LISTEN".into());
            return;
        }
        if let Some(task) = self.notify_task.take() {
            task.abort();
        }
        self.notify_task = Some(worker::spawn_notify(
            &self.runtime,
            ctx,
            self.tx.clone(),
            config,
            channels.clone(),
        ));
        self.status = format!("listening on {}", channels.join(", "));
    }

    fn persist_connections(&mut self) {
        let path = self
            .connections_path
            .clone()
            .or_else(Connections::default_path);
        if let Some(path) = path {
            if let Err(error) = self.saved.save(&path) {
                self.error = Some(format!("connections save failed: {error}"));
            } else {
                self.connections_path = Some(path);
            }
        }
    }

    // ------------------------------------------------------------------ UI

    fn topbar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut connect_clicked = false;
        let mut connect_saved: Option<ConnectionConfig> = None;
        let mut open_palette = false;
        egui::Panel::top("topbar")
            .frame(
                egui::Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .inner_margin(Margin::symmetric(14, 9)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let (mark_rect, _) =
                        ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(mark_rect, CornerRadius::same(7), theme::blue());
                    ui.painter().text(
                        mark_rect.center(),
                        Align2::CENTER_CENTER,
                        "p",
                        FontId::new(16.0, egui::FontFamily::Proportional),
                        theme::on_accent(),
                    );
                    ui.label(RichText::new("pgx").size(17.0).strong().color(theme::ink()));
                    if self.connection.is_some() && !self.show_connect_form {
                        let label = self
                            .connection_config
                            .as_ref()
                            .map(|config| config.dbname.clone())
                            .filter(|name| !name.trim().is_empty())
                            .unwrap_or_else(|| compact_connection(&self.connection_label));
                        let pill = egui::Frame::new()
                            .fill(theme::panel_hi())
                            .stroke(Stroke::new(1.0, theme::line()))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new("●").size(9.0).color(
                                        if self.connection_lost {
                                            theme::red()
                                        } else {
                                            theme::teal()
                                        },
                                    ));
                                    ui.label(
                                        RichText::new(label)
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::ink()),
                                    );
                                    ui.label(RichText::new("⌄").size(10.0).color(theme::faint()));
                                });
                            });
                        let pill_response = ui.interact(
                            pill.response.rect,
                            ui.make_persistent_id("connection_pill"),
                            egui::Sense::click(),
                        );
                        if pill_response.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if pill_response.on_hover_text("Manage connections").clicked() {
                            self.page = Page::Connections;
                        }
                    } else if ui
                        .add(
                            egui::Button::new(
                                RichText::new(if self.connect_or_connected() {
                                    "Connecting…".to_owned()
                                } else {
                                    "Connect".to_owned()
                                })
                                .size(11.0)
                                .color(theme::blue()),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        self.show_connect_form = !self.show_connect_form;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("?").size(14.0).color(theme::muted()),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Help (F1)")
                            .clicked()
                        {
                            self.help_open = true;
                        }
                        let bell = if self.notifications.is_empty() {
                            "◌".to_owned()
                        } else {
                            format!("◉ {}", self.notifications.len())
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(bell).size(12.5).color(
                                    if self.notifications.is_empty() {
                                        theme::muted()
                                    } else {
                                        theme::blue()
                                    },
                                ))
                                .frame(false),
                            )
                            .on_hover_text("Notifications")
                            .clicked()
                        {
                            self.notifications_open = true;
                        }
                        ui.add_space(4.0);
                        let search = egui::Frame::new()
                            .fill(theme::canvas())
                            .stroke(Stroke::new(1.0, theme::line()))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.set_width(236.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(RichText::new("⌕").size(14.0).color(theme::faint()));
                                    ui.label(
                                        RichText::new("Search tables & commands…")
                                            .size(11.5)
                                            .color(theme::faint()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        egui::Frame::new()
                                            .fill(theme::panel_hi())
                                            .stroke(Stroke::new(1.0, theme::line()))
                                            .corner_radius(CornerRadius::same(4))
                                            .inner_margin(Margin::symmetric(5, 1))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("Ctrl P")
                                                        .monospace()
                                                        .size(9.0)
                                                        .color(theme::faint()),
                                                );
                                            });
                                    });
                                });
                            });
                        let search_response = ui.interact(
                            search.response.rect,
                            ui.make_persistent_id("palette_trigger"),
                            egui::Sense::click(),
                        );
                        if search_response.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if search_response
                            .on_hover_text("Command palette (Ctrl+P)")
                            .clicked()
                        {
                            open_palette = true;
                        }
                    });
                });
                if self.show_connect_form {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add(
                            egui::TextEdit::singleline(&mut self.url_input)
                                .hint_text("postgres://user:password@host:5432/db")
                                .desired_width(380.0)
                                .margin(Margin::symmetric(9, 5))
                                .frame(
                                    egui::Frame::new()
                                        .fill(theme::canvas())
                                        .stroke(Stroke::new(1.0, theme::line()))
                                        .corner_radius(CornerRadius::same(6)),
                                ),
                        );
                        if theme::primary_button(ui, "Connect", !self.connecting).clicked() {
                            connect_clicked = true;
                        }
                        if self.connecting {
                            ui.spinner();
                            ui.label(
                                RichText::new("connecting…")
                                    .size(11.0)
                                    .color(theme::muted()),
                            );
                        }
                        let entries = self.saved.entries().to_vec();
                        if !entries.is_empty() {
                            egui::ComboBox::from_id_salt("saved_connections")
                                .selected_text("Saved connections")
                                .show_ui(ui, |ui| {
                                    for entry in &entries {
                                        let label = format!("{} · {}", entry.name, entry.handle());
                                        if ui.selectable_label(false, label).clicked() {
                                            connect_saved = Some(entry.to_config());
                                        }
                                    }
                                });
                        }
                    });
                }
            });
        if open_palette {
            self.palette_open = true;
            self.palette_query.clear();
            self.palette_selected = 0;
        }
        if let Some(config) = connect_saved {
            self.connect_config(ctx, config);
        } else if connect_clicked {
            self.connect_url(ctx, &self.url_input.clone());
        }
    }

    fn connect_or_connected(&self) -> bool {
        self.connecting || self.connection.is_some()
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let mut reconnect_clicked = false;
        egui::Panel::bottom("status_bar")
            .frame(
                egui::Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .inner_margin(Margin::symmetric(14, 5)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if let Some(recording) = self.macro_recording.as_ref() {
                        let label = format!("● rec {}", recording.name);
                        ui.label(RichText::new(label).size(11.0).color(theme::red()));
                        if card_button(ui, "Stop", false).clicked() {
                            self.stop_macro_recording();
                        }
                    }
                    if self.running {
                        ui.spinner();
                    }
                    if self.connection_lost
                        && theme::primary_button(ui, "Reconnect", true).clicked()
                    {
                        reconnect_clicked = true;
                    }
                    let dot_color = if self.connection.is_some() {
                        if self.connection_lost {
                            theme::red()
                        } else {
                            theme::teal()
                        }
                    } else {
                        theme::faint()
                    };
                    ui.label(RichText::new("●").size(9.0).color(dot_color));
                    ui.label(
                        RichText::new(compact_connection(&self.connection_label))
                            .monospace()
                            .size(10.5)
                            .color(theme::muted()),
                    );
                    egui::Frame::new()
                        .fill(theme::panel_hi())
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(6, 1))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("txn {}", self.txn))
                                    .monospace()
                                    .size(9.5)
                                    .color(theme::muted()),
                            );
                        });
                    ui.label(RichText::new(&self.status).size(11.0).color(theme::muted()));
                    if self.config.read_only {
                        ui.label(
                            RichText::new("READ-ONLY")
                                .monospace()
                                .size(9.5)
                                .color(theme::amber()),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let (line, col) = line_col(&self.sql, self.editor_cursor);
                        ui.label(
                            RichText::new(format!("Ln {line}, Col {col}"))
                                .monospace()
                                .size(10.0)
                                .color(theme::faint()),
                        );
                        if self.config.wrap {
                            egui::Frame::new()
                                .fill(theme::panel_hi())
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("wrap")
                                            .monospace()
                                            .size(9.0)
                                            .color(theme::faint()),
                                    );
                                });
                        }
                    });
                });
            });
        if reconnect_clicked {
            let ctx = ui.ctx().clone();
            if let Some(config) = self.connection_config.clone() {
                self.connect_config(&ctx, config);
            }
        }
    }

    fn activity_rail(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut goto: Option<Page> = None;
        let mut help = false;
        egui::Panel::left("activity_rail")
            .exact_size(58.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .inner_margin(Margin::symmetric(2, 8)),
            )
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for page in Page::ALL {
                        if page == Page::Settings {
                            continue;
                        }
                        if rail_button(ui, page_glyph(page), page.label(), self.page == page)
                            .clicked()
                        {
                            goto = Some(page);
                        }
                    }
                    ui.add_space((ui.available_height() - 104.0).max(8.0));
                    if rail_button(
                        ui,
                        page_glyph(Page::Settings),
                        "Settings",
                        self.page == Page::Settings,
                    )
                    .clicked()
                    {
                        goto = Some(Page::Settings);
                    }
                    if rail_button(ui, "?", "Help", false).clicked() {
                        help = true;
                    }
                });
            });
        if let Some(page) = goto {
            self.page = page;
            if page == Page::Schema && !self.graph_loaded && self.connection.is_some() {
                self.refresh_graph(ctx);
            }
        }
        if help {
            self.help_open = true;
        }
    }

    fn schema_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut refresh = false;
        let rows = schema_tree::visible_rows(
            &self.schemas,
            &self.children,
            &self.expanded,
            &self.schema_filter,
        );
        let selected_id = self.tree_selected.clone();
        let mut toggle: Option<CatalogNode> = None;
        let mut detail: Option<CatalogNode> = None;
        let database = self
            .connection_config
            .as_ref()
            .map(|config| config.dbname.clone())
            .unwrap_or_default();
        egui::Panel::left("schema_panel")
            .resizable(true)
            .default_size(268.0)
            .min_size(190.0)
            .max_size(420.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .inner_margin(Margin::symmetric(12, 12)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    ui.label(
                        RichText::new("Schema")
                            .size(12.0)
                            .strong()
                            .color(theme::ink()),
                    );
                    if !database.is_empty() {
                        ui.label(
                            RichText::new(&database)
                                .monospace()
                                .size(10.0)
                                .color(theme::faint()),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Refresh").size(10.5).color(theme::blue()),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Reload schema catalog")
                            .clicked()
                        {
                            refresh = true;
                        }
                    });
                });
                ui.add_space(8.0);
                egui::Frame::new()
                    .fill(theme::canvas())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new("⌕").size(12.0).color(theme::faint()));
                            ui.add(
                                egui::TextEdit::singleline(&mut self.schema_filter)
                                    .hint_text("Filter relations, columns…")
                                    .frame(egui::Frame::NONE)
                                    .desired_width((ui.available_width() - 22.0).max(60.0))
                                    .font(FontId::new(11.5, egui::FontFamily::Proportional)),
                            );
                            if !self.schema_filter.is_empty()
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
                                self.schema_filter.clear();
                            }
                        });
                    });
                ui.add_space(8.0);
                if rows.is_empty() {
                    ui.add_space(18.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(if self.connection.is_some() {
                                "No relations match"
                            } else {
                                "Not connected"
                            })
                            .size(11.5)
                            .color(theme::muted()),
                        );
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(if self.connection.is_some() {
                                "Try a different filter or refresh the catalog."
                            } else {
                                "Connect to browse schemas, tables and columns."
                            })
                            .size(10.5)
                            .color(theme::faint()),
                        );
                    });
                } else {
                    egui::ScrollArea::both()
                        .id_salt("schema_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            for row in &rows {
                                self.tree_row(
                                    ui,
                                    row,
                                    selected_id.as_deref(),
                                    &mut toggle,
                                    &mut detail,
                                );
                            }
                        });
                }
            });
        if refresh {
            self.refresh_schemas(ctx);
        }
        if let Some(node) = toggle {
            self.toggle_tree(ctx, node);
        }
        if let Some(node) = detail {
            self.request_detail(ctx, node);
        }
    }

    fn tree_row(
        &self,
        ui: &mut egui::Ui,
        row: &TreeRow,
        selected_id: Option<&str>,
        toggle: &mut Option<CatalogNode>,
        detail: &mut Option<CatalogNode>,
    ) {
        let selected = selected_id == Some(row.node.id.as_str());
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 25.0), egui::Sense::click());
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, CornerRadius::same(4), theme::blue_soft());
            painter.rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(rect.left(), rect.top() + 4.0),
                    egui::vec2(2.0, rect.height() - 8.0),
                ),
                CornerRadius::same(1),
                theme::blue(),
            );
        } else if response.hovered() {
            painter.rect_filled(rect, CornerRadius::same(4), theme::panel_hi());
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let indent = 8.0 + row.depth as f32 * 13.0;
        if row.node.has_children {
            let glyph = if row.expanded { "▾" } else { "▸" };
            painter.text(
                egui::pos2(rect.left() + indent, rect.center().y),
                Align2::LEFT_CENTER,
                glyph,
                FontId::new(10.0, egui::FontFamily::Monospace),
                theme::faint(),
            );
        }
        let icon = node_icon(&row.node.kind);
        painter.text(
            egui::pos2(rect.left() + indent + 13.0, rect.center().y),
            Align2::LEFT_CENTER,
            icon,
            FontId::new(10.0, egui::FontFamily::Monospace),
            match &row.node.kind {
                NodeKind::Table | NodeKind::View | NodeKind::MatView => theme::blue(),
                NodeKind::Schema => theme::teal(),
                _ => theme::faint(),
            },
        );
        let text_left = rect.left() + indent + 27.0;
        let label = truncate_to_width(
            ui,
            &row.node.label,
            FontId::new(12.0, egui::FontFamily::Proportional),
            (rect.right() - 8.0 - text_left).max(20.0),
        );
        painter.text(
            egui::pos2(text_left, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::new(12.0, egui::FontFamily::Proportional),
            if selected {
                theme::blue()
            } else {
                theme::ink()
            },
        );
        if response.clicked() {
            if is_relation(&row.node.kind) {
                *detail = Some(row.node.clone());
            } else if row.node.has_children {
                *toggle = Some(row.node.clone());
            }
        }
    }

    fn page_content(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.page {
            Page::Query => self.query_page(ui, ctx),
            Page::History => self.history_page(ui, ctx),
            Page::Snippets => self.snippets_page(ui, ctx),
            Page::Pinned => self.pinned_page(ui),
            Page::Connections => self.connections_page(ui, ctx),
            Page::Schema => self.schema_page(ui, ctx),
            Page::Settings => self.settings_page(ui, ctx),
            Page::Macros => self.macros_page(ui, ctx),
        }
    }

    fn query_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.load_grid_config();
        let result_elapsed = self.result_elapsed_ms;
        let mut grid_action: Option<GridAction> = None;
        let can_run = self.connection.is_some() && !self.running;
        egui::Panel::bottom("results_panel")
            .resizable(true)
            .default_size(350.0)
            .min_size(170.0)
            .max_size((ui.available_height() - 190.0).max(170.0))
            .frame(
                egui::Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .inner_margin(Margin::same(0)),
            )
            .show(ui, |ui| {
                grid_action = results::render(
                    ui,
                    &self.results,
                    &mut self.active_result,
                    &mut self.grid,
                    result_elapsed,
                    self.error.as_deref(),
                    can_run,
                    ctx,
                );
            });
        if let Some(action) = grid_action {
            self.handle_grid_action(action, ctx);
        }
        self.editor_panel(ui, ctx);
    }

    fn pin_current_results(&mut self) {
        if self.results.is_empty() {
            self.error = Some("no results to pin".into());
            return;
        }
        let name = format!("snapshot {}", self.pinned.len() + 1);
        self.pinned.push(PinnedResult {
            name: name.clone(),
            sets: self.results.clone(),
            sql: (!self.result_sql.is_empty()).then(|| self.result_sql.clone()),
        });
        self.status = format!("pinned {name}");
    }

    fn handle_grid_action(&mut self, action: GridAction, ctx: &egui::Context) {
        match action {
            GridAction::Inspect { row, col, value } => {
                self.inspect = Some((row, col, value));
            }
            GridAction::Edit { row, col } => {
                if self.config.read_only {
                    self.error = Some("read-only: inline editing disabled".into());
                    return;
                }
                let Some(table) = infer_table(&self.result_sql) else {
                    self.error = Some("cannot infer table — run SELECT ... FROM table".into());
                    return;
                };
                let Some(set) = self.results.get(self.active_result) else {
                    return;
                };
                let Some(column) = set.columns.get(col).cloned() else {
                    return;
                };
                let Some(key_column) = set.columns.first().cloned() else {
                    return;
                };
                let Some(row_data) = set.rows.get(row) else {
                    return;
                };
                let Some(key_value) = row_data.first().and_then(|cell| cell.clone()) else {
                    self.error = Some("cannot edit: key value is NULL".into());
                    return;
                };
                let value = row_data
                    .get(col)
                    .and_then(|cell| cell.clone())
                    .unwrap_or_default();
                self.cell_edit = Some(CellEdit {
                    row,
                    col,
                    table,
                    column,
                    key_column,
                    key_value,
                    value,
                });
            }
            GridAction::DeleteRow { row } => self.stage_row_delete(row),
            GridAction::Pin => self.pin_current_results(),
            GridAction::Pager => {
                let text = self.results_text();
                if text.trim().is_empty() {
                    self.error = Some("nothing to page — run a query first".into());
                } else {
                    self.open_pager("results", text);
                }
            }
            GridAction::CopyWizard => {
                self.copy_wizard = Some(CopyWizard::default());
            }
            GridAction::Export => {
                if self.results.get(self.active_result).is_some() {
                    self.export_dialog = Some(ExportDialog {
                        format: Format::Csv,
                        path: "export.csv".into(),
                    });
                } else {
                    self.error = Some("nothing to export".into());
                }
            }
            GridAction::CopyRow { row } => {
                if let Some(set) = self.results.get(self.active_result) {
                    let text = results::format_row(set, row);
                    ctx.copy_text(text);
                    self.status = "row copied".into();
                }
            }
            GridAction::Compare => {
                if let Some(pinned) = self.pinned.last().cloned() {
                    self.compare_with_pinned(&pinned);
                } else {
                    self.error = Some("pin a result first".into());
                }
            }
            GridAction::Lineage => self.show_lineage(),
            GridAction::ExplainPlan => {
                if let Some(text) = self.active_plan_text() {
                    let sql = if self.result_sql.trim().is_empty() {
                        self.sql.clone()
                    } else {
                        self.result_sql.clone()
                    };
                    self.record_explain_plan(&sql);
                    self.open_pager("EXPLAIN plan", text);
                } else {
                    self.error = Some("no EXPLAIN plan in the active result".into());
                }
            }
            GridAction::ToggleExpanded => {
                self.status = if self.grid.expanded {
                    "expanded rows".into()
                } else {
                    "table rows".into()
                };
            }
            GridAction::Run => self.run_query(ctx, false),
            GridAction::SettingsChanged => {
                self.save_grid_config();
            }
            GridAction::Copied { message } => {
                self.status = message;
            }
            GridAction::DuplicateRow { row } => {
                if self.config.read_only {
                    self.error = Some("read-only: write rejected".into());
                    return;
                }
                let Some(table) = infer_table(&self.result_sql) else {
                    self.error = Some("cannot infer table — run SELECT ... FROM table".into());
                    return;
                };
                let Some(set) = self.results.get(self.active_result) else {
                    return;
                };
                let Some(row_data) = set.rows.get(row).cloned() else {
                    return;
                };
                let columns = set.columns.clone();
                let sql = format!(
                    "INSERT INTO {} ({}) VALUES ({})",
                    quote_table_ref(&table),
                    columns
                        .iter()
                        .map(|c| quote_ident(c))
                        .collect::<Vec<_>>()
                        .join(", "),
                    row_data
                        .iter()
                        .map(|cell| match cell {
                            Some(value) => sql_literal(value),
                            None => "NULL".into(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                if self.pre_edit_results.is_none() {
                    self.pre_edit_results = Some(self.results.clone());
                }
                self.data_edits.push(sql);
                self.status = format!(
                    "staged duplicate insert {} — commit with toolbar",
                    self.data_edits.len()
                );
            }
            GridAction::InsertRow => {
                if self.config.read_only {
                    self.error = Some("read-only: write rejected".into());
                    return;
                }
                let Some(table) = infer_table(&self.result_sql) else {
                    self.error = Some("cannot infer table — run SELECT ... FROM table".into());
                    return;
                };
                let Some(set) = self.results.get(self.active_result) else {
                    return;
                };
                self.insert_row = Some(InsertRowState {
                    table,
                    columns: set.columns.clone(),
                    values: vec![String::new(); set.columns.len()],
                });
            }
        }
    }

    fn grid_columns_key(&self) -> Option<String> {
        let set = self.results.get(self.active_result)?;
        (!set.columns.is_empty()).then(|| set.columns.join("|"))
    }

    fn load_grid_config(&mut self) {
        let key = self.grid_columns_key();
        if key == self.grid_config_key {
            return;
        }
        self.grid_config_key = key.clone();
        let Some(key) = key else {
            return;
        };
        let column_count = self
            .results
            .get(self.active_result)
            .map_or(0, |set| set.columns.len());
        self.grid.set_persisted_widths(
            self.config
                .column_widths
                .get(&key)
                .map_or(&[][..], Vec::as_slice),
        );
        self.grid.hidden_columns.clear();
        if let Some(hidden) = self.config.hidden_columns.get(&key) {
            let hidden: std::collections::HashSet<usize> = hidden
                .iter()
                .copied()
                .filter(|index| *index < column_count)
                .collect();
            if hidden.len() < column_count {
                self.grid.hidden_columns = hidden;
            }
        }
        self.grid.frozen_cols = self
            .config
            .frozen_columns
            .get(&key)
            .copied()
            .unwrap_or(0)
            .min(4);
    }

    fn save_grid_config(&mut self) {
        let Some(key) = self.grid_columns_key() else {
            return;
        };
        let widths = self.grid.explicit_width_values();
        if widths.iter().any(|width| *width > 0.0) {
            self.config.column_widths.insert(key.clone(), widths);
        } else {
            self.config.column_widths.remove(&key);
        }
        let mut hidden: Vec<usize> = self.grid.hidden_columns.iter().copied().collect();
        hidden.sort_unstable();
        if hidden.is_empty() {
            self.config.hidden_columns.remove(&key);
        } else {
            self.config.hidden_columns.insert(key.clone(), hidden);
        }
        if self.grid.frozen_cols == 0 {
            self.config.frozen_columns.remove(&key);
        } else {
            self.config
                .frozen_columns
                .insert(key, self.grid.frozen_cols);
        }
        if let Err(error) = self.config.save() {
            self.error = Some(format!("config save failed: {error}"));
        }
    }

    fn editor_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut run = false;
        let mut run_all = false;
        let mut cancel = false;
        let mut commit = false;
        let mut rollback = false;
        let mut format = false;
        let mut cursor_info: Option<(Option<(usize, usize)>, usize)> = None;
        let mut sql_changed = false;
        let mut tab_click: Option<usize> = None;
        let mut tab_close: Option<usize> = None;
        let mut new_tab = false;
        let mut file_action: Option<&'static str> = None;

        egui::Frame::new()
            .fill(theme::surface())
            .inner_margin(Margin::same(0))
            .show(ui, |ui| {
                egui::Frame::new()
                    .fill(theme::surface())
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let scroll = egui::ScrollArea::horizontal()
                                .id_salt("editor_tabs")
                                .max_width((ui.available_width() - 330.0).max(180.0));
                            scroll.show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for (index, tab) in self.tabs.iter().enumerate() {
                                        let selected = index == self.active_tab;
                                        let dirty = tab.sql != tab.saved_sql;
                                        let label = if dirty {
                                            format!("{} ●", tab.name)
                                        } else {
                                            tab.name.clone()
                                        };
                                        let closable = self.tabs.len() > 1;
                                        let (response, closed) =
                                            editor_tab(ui, index, &label, selected, closable);
                                        if response.clicked() {
                                            tab_click = Some(index);
                                        }
                                        if response.middle_clicked() {
                                            tab_close = Some(index);
                                        }
                                        if closed {
                                            tab_close = Some(index);
                                        }
                                    }
                                });
                            });
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("+").size(14.0).color(theme::muted()),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text("New tab")
                                .clicked()
                            {
                                new_tab = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if theme::primary_button(
                                    ui,
                                    "Run",
                                    self.connection.is_some() && !self.running,
                                )
                                .on_hover_text("Run statement or selection (Ctrl+Enter)")
                                .clicked()
                                {
                                    run = true;
                                }
                                if self.running
                                    && theme::secondary_button(ui, "Cancel", true).clicked()
                                {
                                    cancel = true;
                                }
                                if theme::secondary_button(
                                    ui,
                                    "Run buffer",
                                    self.connection.is_some() && !self.running,
                                )
                                .on_hover_text("Run whole buffer (Ctrl+F5)")
                                .clicked()
                                {
                                    run_all = true;
                                }
                                ui.menu_button(
                                    RichText::new("File ⌄").size(11.5).color(theme::muted()),
                                    |ui| {
                                        ui.set_min_width(190.0);
                                        if ui.button("Open SQL file…").clicked() {
                                            file_action = Some("open");
                                            ui.close();
                                        }
                                        if ui.button("Save").clicked() {
                                            file_action = Some("save");
                                            ui.close();
                                        }
                                        if ui.button("Save as…").clicked() {
                                            file_action = Some("save_as");
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Run SQL file…").clicked() {
                                            file_action = Some("run_file");
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button("Export schema SVG…").clicked() {
                                            file_action = Some("schema_svg");
                                            ui.close();
                                        }
                                        if ui.button("Export schema text…").clicked() {
                                            file_action = Some("schema_text");
                                            ui.close();
                                        }
                                    },
                                );
                                if toolbar_button(ui, "Format", false)
                                    .on_hover_text("Format SQL (Ctrl+Shift+F)")
                                    .clicked()
                                {
                                    format = true;
                                }
                                if !self.data_edits.is_empty() {
                                    if theme::primary_button(
                                        ui,
                                        &format!("Commit {}", self.data_edits.len()),
                                        true,
                                    )
                                    .on_hover_text("Review and run staged cell edits")
                                    .clicked()
                                    {
                                        commit = true;
                                    }
                                    if theme::secondary_button(ui, "Rollback", true).clicked() {
                                        rollback = true;
                                    }
                                }
                            });
                        });
                    });
                let (line, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(line, 0.0, theme::line());

                if !self.data_edits.is_empty() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add_space(2.0);
                        ember_chip(
                            ui,
                            &format!("{} staged edit(s)", self.data_edits.len()),
                            theme::amber(),
                            theme::panel_hi(),
                        );
                        ui.label(
                            RichText::new(
                                "Commit applies them in one transaction; Rollback discards.",
                            )
                            .size(10.5)
                            .color(theme::faint()),
                        );
                    });
                }

                if self.find.open {
                    let mut find_next = false;
                    let mut replace_next = false;
                    let mut replace_all = false;
                    let mut close_find = false;
                    egui::Frame::new()
                        .fill(theme::panel_hi())
                        .stroke(Stroke::new(1.0, theme::line()))
                        .inner_margin(Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("Find")
                                        .size(10.5)
                                        .strong()
                                        .color(theme::muted()),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.find.query)
                                        .hint_text("search text")
                                        .desired_width(170.0),
                                );
                                ui.checkbox(&mut self.find.case_sensitive, "Aa");
                                ui.label(
                                    RichText::new("Replace")
                                        .size(10.5)
                                        .strong()
                                        .color(theme::muted()),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.find.replacement)
                                        .hint_text("replacement")
                                        .desired_width(170.0),
                                );
                                if card_button(ui, "Next", false).clicked() {
                                    find_next = true;
                                }
                                if card_button(ui, "Replace", false).clicked() {
                                    replace_next = true;
                                }
                                if card_button(ui, "All", false).clicked() {
                                    replace_all = true;
                                }
                                if card_button(ui, "×", false).clicked() {
                                    close_find = true;
                                }
                            });
                        });
                    if find_next {
                        self.find_next_match();
                    }
                    if replace_next {
                        self.replace_next_match();
                    }
                    if replace_all {
                        self.replace_all_matches();
                    }
                    if close_find {
                        self.find.open = false;
                    }
                }

                if self.completion.open && !self.completion.candidates.is_empty() {
                    egui::Frame::new()
                        .fill(theme::panel_hi())
                        .stroke(Stroke::new(1.0, theme::line()))
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            let mut accepted: Option<String> = None;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("complete:")
                                        .monospace()
                                        .size(9.5)
                                        .color(theme::faint()),
                                );
                                for (label, detail) in &self.completion.candidates {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!("{label} · {detail}"))
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(theme::blue()),
                                            )
                                            .frame(false),
                                        )
                                        .clicked()
                                    {
                                        accepted = Some(label.clone());
                                    }
                                }
                            });
                            if let Some(label) = accepted {
                                self.accept_completion(&label);
                            }
                        });
                }

                let wrap = self.config.wrap;
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap_width: f32| {
                    sql_layouter(ui, buf.as_str(), wrap_width, wrap)
                };
                let line_count = self.sql.lines().count().max(1);
                let (cursor_line, _) = line_col(&self.sql, self.editor_cursor);
                let tab_id = self
                    .tabs
                    .get(self.active_tab)
                    .map(|tab| tab.id)
                    .unwrap_or(0);
                egui::Frame::new()
                    .fill(theme::canvas())
                    .inner_margin(Margin::same(0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt(("sql_editor", tab_id))
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    ui.vertical(|ui| {
                                        ui.add_space(12.0);
                                        ui.set_width(44.0);
                                        for number in 1..=line_count {
                                            let current = number == cursor_line;
                                            ui.add_sized(
                                                [44.0, 18.0],
                                                egui::Label::new(
                                                    RichText::new(format!("{number:>3}"))
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if current {
                                                            theme::blue()
                                                        } else {
                                                            theme::faint()
                                                        }),
                                                ),
                                            );
                                        }
                                    });
                                    let output = egui::TextEdit::multiline(&mut self.sql)
                                        .code_editor()
                                        .id_salt(("sql_text", tab_id))
                                        .frame(egui::Frame::NONE)
                                        .margin(Margin::symmetric(12, 12))
                                        .desired_width((ui.available_width() - 10.0).max(300.0))
                                        .desired_rows(line_count.max(12))
                                        .font(FontId::new(12.5, egui::FontFamily::Monospace))
                                        .layouter(&mut layouter)
                                        .show(ui);
                                    if output.response.changed() {
                                        sql_changed = true;
                                    }
                                    if ui.memory(|memory| memory.focused().is_none()) {
                                        output.response.request_focus();
                                    }
                                    if let Some(range) = output.cursor_range {
                                        let range = range.sorted_cursors();
                                        let selection = (range[0].index.0 < range[1].index.0)
                                            .then_some((range[0].index.0, range[1].index.0));
                                        cursor_info = Some((selection, range[0].index.0));
                                    }
                                });
                            });
                    });
            });

        if let Some(index) = tab_click {
            self.switch_tab(index);
        }
        if let Some(index) = tab_close {
            self.close_tab_at(index);
        }
        if new_tab {
            self.new_tab();
        }
        if format {
            self.format_editor();
        }
        if let Some(action) = file_action {
            match action {
                "open" => {
                    self.dialog = Some(FileDialog {
                        kind: FileDialogKind::Open,
                        path: String::new(),
                    });
                }
                "save" => self.write_file(None),
                "save_as" => {
                    let path = self
                        .tabs
                        .get(self.active_tab)
                        .and_then(|tab| tab.path.clone())
                        .unwrap_or_else(|| "query.sql".into());
                    self.dialog = Some(FileDialog {
                        kind: FileDialogKind::SaveAs,
                        path,
                    });
                }
                "run_file" => {
                    self.dialog = Some(FileDialog {
                        kind: FileDialogKind::RunFile,
                        path: String::new(),
                    });
                }
                "schema_svg" => {
                    self.dialog = Some(FileDialog {
                        kind: FileDialogKind::SchemaSvg,
                        path: "schema.svg".into(),
                    });
                }
                "schema_text" => {
                    self.dialog = Some(FileDialog {
                        kind: FileDialogKind::SchemaText,
                        path: "schema.txt".into(),
                    });
                }
                _ => {}
            }
        }
        if let Some((selection, cursor)) = cursor_info {
            self.editor_selection = selection;
            self.editor_cursor = cursor;
        }
        if sql_changed {
            self.sync_tab();
            self.refresh_completion();
        }
        if cancel {
            if let Some(connection) = &self.connection {
                connection.cancel();
            }
            self.status = "cancelling...".into();
        }
        if rollback {
            self.rollback_edits();
        }
        if commit {
            self.commit_edits();
        }
        if run {
            self.run_query(ctx, false);
        } else if run_all {
            self.run_query(ctx, true);
        }
    }

    fn history_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut entries: Vec<HistoryEntry> = self
            .history
            .entries()
            .iter()
            .rev()
            .filter(|entry| self.history_scope_all || entry.connection == self.connection_identity)
            .filter(|entry| {
                let needle = self.history_filter.trim().to_ascii_lowercase();
                needle.is_empty() || entry.sql.to_ascii_lowercase().contains(&needle)
            })
            .cloned()
            .collect();
        entries.sort_by_key(|entry| !entry.pinned);
        let mut action: Option<(&'static str, HistoryEntry)> = None;
        let mut refresh = false;
        page_header(
            ui,
            "history",
            "History",
            "Persisted queries for this connection · pin, insert or run",
            |_ui| {},
        );
        surface_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(
                    egui::TextEdit::singleline(&mut self.history_filter)
                        .hint_text("Filter history…")
                        .desired_width(300.0)
                        .margin(Margin::symmetric(8, 5)),
                );
                ui.checkbox(&mut self.history_scope_all, "all connections");
                if ui
                    .add(egui::Button::new(RichText::new("Refresh").size(11.0)))
                    .clicked()
                {
                    refresh = true;
                }
            });
        });
        ui.add_space(10.0);
        if refresh {
            self.history = self
                .history_path
                .as_ref()
                .map(History::load)
                .unwrap_or_default();
        }
        egui::ScrollArea::vertical()
            .id_salt("history_page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if entries.is_empty() {
                    empty_state(
                        ui,
                        "◷",
                        "No history yet",
                        "Executed queries appear here with timing, status and pinning.",
                    );
                }
                for entry in &entries {
                    let row = list_row(
                        ui,
                        ("history", &entry.connection, entry.at, &entry.sql),
                        false,
                        |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(
                                    RichText::new(if entry.success {
                                        "✓ ok"
                                    } else {
                                        "✗ error"
                                    })
                                    .size(10.5)
                                    .strong()
                                    .color(if entry.success {
                                        theme::teal()
                                    } else {
                                        theme::red()
                                    }),
                                );
                                ui.label(
                                    RichText::new(format!("{} ms", entry.duration_ms))
                                        .monospace()
                                        .size(10.0)
                                        .color(theme::faint()),
                                );
                                ui.label(
                                    RichText::new(relative_age(entry.at))
                                        .size(10.0)
                                        .color(theme::faint()),
                                );
                                if entry.pinned {
                                    ui.label(RichText::new("★").color(theme::amber()));
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if card_button(ui, "Insert", false).clicked() {
                                        action = Some(("insert", entry.clone()));
                                    }
                                    if card_button(ui, "Run", false).clicked() {
                                        action = Some(("run", entry.clone()));
                                    }
                                    if card_button(ui, "Copy", false).clicked() {
                                        ctx.copy_text(entry.sql.clone());
                                    }
                                    if card_button(
                                        ui,
                                        if entry.pinned { "Unpin" } else { "Pin" },
                                        false,
                                    )
                                    .clicked()
                                    {
                                        action = Some(("pin", entry.clone()));
                                    }
                                });
                            });
                            ui.add_space(3.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(entry.sql.lines().next().unwrap_or(""))
                                        .monospace()
                                        .size(11.5)
                                        .color(theme::ink()),
                                )
                                .truncate(),
                            );
                        },
                    );
                    let _ = row;
                    ui.add_space(6.0);
                }
            });
        if let Some((kind, entry)) = action {
            match kind {
                "insert" => {
                    self.sql.push_str(&entry.sql);
                    self.sync_tab();
                    self.page = Page::Query;
                }
                "run" => {
                    self.page = Page::Query;
                    self.submit_sql(ctx, entry.sql);
                }
                "pin" => {
                    self.history.toggle_pin(&entry.sql, &entry.connection);
                    if let Some(path) = self.history_path.as_ref()
                        && let Err(error) = self.history.rewrite(path)
                    {
                        self.error = Some(format!("history save failed: {error}"));
                    }
                }
                _ => {}
            }
        }
    }

    fn snippets_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(
            ui,
            "snippets",
            "Snippets",
            "Pinned SQL templates in snippets.toml",
            |_ui| {},
        );
        let names: Vec<String> = self
            .snippets
            .names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut load: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            for name in &names {
                if ui
                    .selectable_label(self.snippet_form.editing.as_deref() == Some(name), name)
                    .clicked()
                {
                    load = Some(name.clone());
                }
            }
            if card_button(ui, "New", false).clicked() {
                self.snippet_form = SnippetForm::default();
            }
        });
        if let Some(name) = load
            && let Some(snippet) = self.snippets.get(&name)
        {
            self.snippet_form = SnippetForm {
                editing: Some(name.clone()),
                name: name.clone(),
                body: snippet.body.clone(),
                description: snippet.description.clone(),
            };
        }
        ui.add_space(10.0);
        surface_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    field_label(ui, "NAME");
                    text_field(ui, &mut self.snippet_form.name, "snippet name", 190.0);
                });
                ui.vertical(|ui| {
                    field_label(ui, "DESCRIPTION");
                    text_field(
                        ui,
                        &mut self.snippet_form.description,
                        "what this snippet is for",
                        340.0,
                    );
                });
            });
            ui.add_space(8.0);
            field_label(ui, "BODY");
            code_field(
                ui,
                &mut self.snippet_form.body,
                9,
                ui.available_width().clamp(320.0, 860.0),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if theme::primary_button(ui, "Save", true).clicked() {
                    match self.snippets.upsert(
                        &self.snippet_form.name,
                        &self.snippet_form.body,
                        &self.snippet_form.description,
                    ) {
                        Ok(()) => {
                            if let Some(path) = self.snippets_path.as_ref()
                                && let Err(error) = self.snippets.save_to_path(path)
                            {
                                self.error = Some(error);
                            }
                            self.status = format!("saved snippet {}", self.snippet_form.name);
                            self.snippet_form.editing = Some(self.snippet_form.name.clone());
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                if card_button(ui, "Insert", false).clicked() {
                    let body = self.snippet_form.body.clone();
                    let names = snippet_placeholders(&body);
                    if names.is_empty() {
                        insert_text_at_cursor(&mut self.sql, &mut self.editor_cursor, &body);
                        self.sync_tab();
                        self.page = Page::Query;
                    } else {
                        self.snippet_prompt = Some(SnippetPrompt {
                            template: body,
                            values: vec![String::new(); names.len()],
                            names,
                            mode: SnippetPromptMode::Insert,
                            snippet_name: self.snippet_form.name.clone(),
                        });
                    }
                }
                if card_button(ui, "Run", false).clicked() {
                    let body = self.snippet_form.body.clone();
                    let names = snippet_placeholders(&body);
                    if names.is_empty() && !body.trim().is_empty() {
                        self.page = Page::Query;
                        self.submit_sql(ctx, body);
                    } else if !names.is_empty() {
                        self.snippet_prompt = Some(SnippetPrompt {
                            template: body,
                            values: vec![String::new(); names.len()],
                            names,
                            mode: SnippetPromptMode::Run,
                            snippet_name: self.snippet_form.name.clone(),
                        });
                    }
                }
                if let Some(name) = self.snippet_form.editing.clone()
                    && card_button(ui, "Delete", true).clicked()
                {
                    self.snippets.remove(&name);
                    if let Some(path) = self.snippets_path.as_ref()
                        && let Err(error) = self.snippets.save_to_path(path)
                    {
                        self.error = Some(error);
                    }
                    self.snippet_form = SnippetForm::default();
                    self.status = format!("deleted snippet {name}");
                }
            });
        });
    }

    fn macros_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(
            ui,
            "macros",
            "Macros",
            "Local SQL and meta command batches in macros.toml",
            |ui| {
                if self.macro_recording.is_some() {
                    if theme::primary_button(ui, "Stop recording", true).clicked() {
                        self.stop_macro_recording();
                    }
                } else if card_button(ui, "Record", false).clicked() {
                    self.macro_record_prompt = Some(String::new());
                }
            },
        );
        let names = self.macros.names();
        let mut load: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            for name in &names {
                if ui
                    .selectable_label(
                        self.macro_form.editing.as_deref() == Some(name.as_str()),
                        name,
                    )
                    .clicked()
                {
                    load = Some(name.clone());
                }
            }
            if card_button(ui, "New", false).clicked() {
                self.macro_form = MacroForm::default();
            }
        });
        if let Some(name) = load
            && let Some(mac) = self.macros.get(&name)
        {
            self.macro_form = MacroForm {
                editing: Some(name.clone()),
                name: name.clone(),
                body: mac.body.clone(),
                description: mac.description.clone(),
            };
        }
        ui.add_space(10.0);
        surface_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.vertical(|ui| {
                    field_label(ui, "NAME");
                    text_field(ui, &mut self.macro_form.name, "macro name", 190.0);
                });
                ui.vertical(|ui| {
                    field_label(ui, "DESCRIPTION");
                    text_field(
                        ui,
                        &mut self.macro_form.description,
                        "what this macro runs",
                        340.0,
                    );
                });
            });
            ui.add_space(8.0);
            field_label(ui, "BODY");
            code_field(
                ui,
                &mut self.macro_form.body,
                9,
                ui.available_width().clamp(320.0, 860.0),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if theme::primary_button(ui, "Save", true).clicked() {
                    let name = self.macro_form.name.clone();
                    match self.macros.upsert(
                        &name,
                        &self.macro_form.body,
                        &self.macro_form.description,
                    ) {
                        Ok(()) => {
                            if let Some(path) = self.macros_path.as_ref()
                                && let Err(error) = self.macros.save_to_path(path)
                            {
                                self.error = Some(error);
                            }
                            self.macro_form.editing = Some(name.clone());
                            self.status = format!("saved macro {name}");
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                if card_button(ui, "Insert", false).clicked() {
                    insert_text_at_cursor(
                        &mut self.sql,
                        &mut self.editor_cursor,
                        &self.macro_form.body,
                    );
                    self.sync_tab();
                    self.page = Page::Query;
                }
                if card_button(ui, "Run", false).clicked() {
                    let body = self.macro_form.body.clone();
                    if !body.trim().is_empty() {
                        self.page = Page::Query;
                        self.submit_sql(ctx, body);
                    }
                }
                if let Some(name) = self.macro_form.editing.clone()
                    && card_button(ui, "Delete", true).clicked()
                {
                    self.macros.remove(&name);
                    if let Some(path) = self.macros_path.as_ref()
                        && let Err(error) = self.macros.save_to_path(path)
                    {
                        self.error = Some(error);
                    }
                    self.macro_form = MacroForm::default();
                    self.status = format!("deleted macro {name}");
                }
            });
        });
    }

    fn pinned_page(&mut self, ui: &mut egui::Ui) {
        page_header(
            ui,
            "pinned",
            "Pinned results",
            "Snapshots of result sets for compare/diff",
            |_ui| {},
        );
        if self.pinned.is_empty() {
            empty_state(
                ui,
                "◈",
                "No pinned results yet",
                "Pin a result set from the results toolbar to compare or revisit it.",
            );
            return;
        }
        let mut action: Option<(usize, &'static str)> = None;
        egui::ScrollArea::vertical()
            .id_salt("pinned_page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (index, pinned) in self.pinned.iter().enumerate() {
                    let row = list_row(ui, ("pinned", index), false, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&pinned.name)
                                    .size(12.5)
                                    .strong()
                                    .color(theme::ink()),
                            );
                            ui.label(
                                RichText::new(format!("{} set(s)", pinned.sets.len().max(1)))
                                    .size(10.5)
                                    .color(theme::faint()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if card_button(ui, "View", false).clicked() {
                                    action = Some((index, "view"));
                                }
                                if card_button(ui, "Compare", false).clicked() {
                                    action = Some((index, "compare"));
                                }
                                if card_button(ui, "Delete", true).clicked() {
                                    action = Some((index, "delete"));
                                }
                            });
                        });
                        if let Some(sql) = &pinned.sql {
                            ui.add_space(2.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(sql.lines().next().unwrap_or(""))
                                        .monospace()
                                        .size(10.5)
                                        .color(theme::muted()),
                                )
                                .truncate(),
                            );
                        }
                    });
                    let _ = row;
                    ui.add_space(6.0);
                }
            });
        if let Some((index, kind)) = action {
            match kind {
                "view" => {
                    if let Some(pinned) = self.pinned.get(index).cloned() {
                        self.results = pinned.sets;
                        self.result_sql = pinned.sql.unwrap_or_default();
                        self.active_result = 0;
                        self.grid.clear_for_new_results();
                        self.page = Page::Query;
                        self.status = format!("viewing {}", pinned.name);
                    }
                }
                "compare" => {
                    if let Some(pinned) = self.pinned.get(index).cloned() {
                        self.compare_with_pinned(&pinned);
                    }
                }
                "delete" if index < self.pinned.len() => {
                    let pinned = self.pinned.remove(index);
                    self.status = format!("removed {}", pinned.name);
                }
                _ => {}
            }
        }
    }

    fn connections_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut new_connection = false;
        page_header(
            ui,
            "connections",
            "Connections",
            "Saved connections in connections.toml",
            |ui| {
                if theme::primary_button(ui, "New connection", self.connections_form.is_none())
                    .clicked()
                {
                    new_connection = true;
                }
            },
        );
        if new_connection {
            self.connections_form = Some(ConnectionFormState::default());
        }
        let entries = self.saved.entries().to_vec();
        let mut connect: Option<SavedConnection> = None;
        let mut test: Option<SavedConnection> = None;
        let mut edit: Option<SavedConnection> = None;
        let mut delete: Option<String> = None;
        let mut duplicate: Option<SavedConnection> = None;
        egui::ScrollArea::vertical()
            .id_salt("connections_page")
            .max_height(280.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if entries.is_empty() {
                    empty_state(
                        ui,
                        "⇄",
                        "No saved connections",
                        "Add a connection URL to connect with one click later.",
                    );
                }
                for entry in &entries {
                    let current = self
                        .connection_config
                        .as_ref()
                        .is_some_and(|config| connection_matches_config(config, entry));
                    let row = list_row(ui, ("connection", &entry.name), current, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            ui.label(
                                RichText::new(&entry.name)
                                    .size(12.5)
                                    .strong()
                                    .color(theme::ink()),
                            );
                            if current {
                                chip(ui, "current", theme::teal(), theme::teal_soft());
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(mask_secrets(&entry.url()))
                                        .monospace()
                                        .size(10.5)
                                        .color(theme::muted()),
                                )
                                .truncate(),
                            );
                        });
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if card_button(ui, "Connect", false).clicked() {
                                connect = Some(entry.clone());
                            }
                            if card_button(ui, "Test", false).clicked() {
                                test = Some(entry.clone());
                            }
                            if card_button(ui, "Edit", false).clicked() {
                                edit = Some(entry.clone());
                            }
                            if card_button(ui, "Duplicate", false).clicked() {
                                duplicate = Some(entry.clone());
                            }
                            if card_button(ui, "Copy URL", false).clicked() {
                                ctx.copy_text(entry.url());
                            }
                            if card_button(ui, "Delete", true).clicked() {
                                delete = Some(entry.name.clone());
                            }
                        });
                    });
                    let _ = row;
                    ui.add_space(6.0);
                }
            });
        ui.add_space(8.0);
        if self.connections_form.is_some() {
            let original = self
                .connections_form
                .as_ref()
                .and_then(|form| form.original.clone());
            let mut save = false;
            let mut cancel = false;
            if let Some(form) = self.connections_form.as_mut() {
                surface_card(ui, |ui| {
                    section_label(
                        ui,
                        if original.is_some() {
                            "EDIT CONNECTION"
                        } else {
                            "NEW CONNECTION"
                        },
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        ui.vertical(|ui| {
                            field_label(ui, "NAME");
                            text_field(ui, &mut form.name, "connection name", 180.0);
                        });
                        ui.vertical(|ui| {
                            field_label(ui, "URL");
                            text_field(
                                ui,
                                &mut form.url,
                                "postgres://user:password@host:5432/db",
                                430.0,
                            );
                        });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if theme::primary_button(ui, "Save", true).clicked() {
                            save = true;
                        }
                        if card_button(ui, "Cancel", false).clicked() {
                            cancel = true;
                        }
                    });
                });
            }
            if save {
                let url = self
                    .connections_form
                    .as_ref()
                    .map(|form| form.url.clone())
                    .unwrap_or_default();
                match ConnectionConfig::from_url(&url) {
                    Ok(config) => {
                        let name = original
                            .clone()
                            .or_else(|| {
                                (!config.dbname.trim().is_empty()).then(|| config.dbname.clone())
                            })
                            .unwrap_or_else(|| "connection".into());
                        match saved_from_config(&name, &config) {
                            Ok(entry) => {
                                if let Some(old) = original.as_ref()
                                    && old != &entry.name
                                {
                                    self.saved.remove(old);
                                }
                                self.saved.upsert(entry);
                                self.persist_connections();
                                self.connections_form = None;
                                self.status = format!("saved connection {name}");
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                    Err(error) => self.error = Some(format!("invalid URL: {}", error.message())),
                }
            } else if cancel {
                self.connections_form = None;
            }
        }
        if let Some(entry) = connect {
            self.connect_config(ctx, entry.to_config());
        }
        if let Some(entry) = test {
            worker::spawn_conn_test(
                &self.runtime,
                ctx,
                self.tx.clone(),
                entry.name.clone(),
                entry.to_config(),
            );
            self.status = format!("testing {}...", entry.name);
        }
        if let Some(entry) = edit {
            self.connections_form = Some(ConnectionFormState {
                original: Some(entry.name.clone()),
                name: entry.name.clone(),
                url: entry.url(),
            });
        }
        if let Some(entry) = duplicate {
            let name = format!("{}-2", entry.name);
            let config = entry.to_config();
            if let Ok(copy) = saved_from_config(&name, &config) {
                self.saved.upsert(copy);
                self.persist_connections();
                self.status = format!("duplicated {}", entry.name);
            }
        }
        if let Some(name) = delete {
            self.saved.remove(&name);
            self.persist_connections();
            self.status = format!("deleted {name}");
        }
    }

    fn schema_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut refresh = false;
        let mut export_svg = false;
        let mut export_text = false;
        let mut open_diff = false;
        let mut detail: Option<CatalogNode> = None;
        page_header(
            ui,
            "schema",
            "Schema graph",
            "Tables, columns and foreign-key relations",
            |ui| {
                if card_button(ui, "Refresh", false).clicked() {
                    refresh = true;
                }
                if card_button(ui, "Diff…", false).clicked() {
                    open_diff = true;
                }
                if card_button(ui, "Export SVG", false).clicked() {
                    export_svg = true;
                }
                if card_button(ui, "Export text", false).clicked() {
                    export_text = true;
                }
                if self.graph_loading {
                    ui.spinner();
                }
            },
        );
        if refresh {
            self.refresh_graph(ctx);
        }
        if open_diff {
            self.schema_diff = Some(SchemaDiffDialog {
                left: self.connection_label.clone(),
                right: String::new(),
                running: false,
            });
        }
        if export_svg {
            self.dialog = Some(FileDialog {
                kind: FileDialogKind::SchemaSvg,
                path: "schema.svg".into(),
            });
        }
        if export_text {
            self.dialog = Some(FileDialog {
                kind: FileDialogKind::SchemaText,
                path: "schema.txt".into(),
            });
        }
        if !self.graph_loaded && !self.graph_loading && self.connection.is_some() {
            self.refresh_graph(ctx);
        }
        let graph = self.schema_graph.clone();
        let needle = self.schema_graph_filter.trim().to_ascii_lowercase();
        let visible: Vec<(usize, &pgx_db::schema_graph::GraphTable)> = graph
            .tables
            .iter()
            .enumerate()
            .filter(|(_, table)| {
                needle.is_empty()
                    || format!("{}.{}", table.schema, table.name)
                        .to_ascii_lowercase()
                        .contains(&needle)
                    || table
                        .columns
                        .iter()
                        .any(|column| column.name.to_ascii_lowercase().contains(&needle))
            })
            .collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new("⌕").size(12.0).color(theme::faint()));
            ui.add(
                egui::TextEdit::singleline(&mut self.schema_graph_filter)
                    .hint_text("Filter tables or columns…")
                    .desired_width(220.0)
                    .margin(Margin::symmetric(7, 3)),
            );
            if !self.schema_graph_filter.is_empty() && ui.button("×").clicked() {
                self.schema_graph_filter.clear();
            }
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "{} tables · {} edges",
                    graph.tables.len(),
                    graph.edges.len()
                ))
                .monospace()
                .size(10.5)
                .color(theme::muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Reset view").clicked() {
                    self.schema_pan = egui::Vec2::ZERO;
                    self.schema_zoom = 1.0;
                }
                ui.label(
                    RichText::new(format!("{:.0}%", self.schema_zoom * 100.0))
                        .monospace()
                        .size(10.5)
                        .color(theme::muted()),
                );
                ui.label(
                    RichText::new("drag pan · wheel zoom · click select · double-click inspect")
                        .size(10.0)
                        .color(theme::faint()),
                );
            });
        });
        ui.add_space(6.0);
        if graph.tables.is_empty() {
            ui.add_space(38.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("◫").size(26.0).color(theme::faint()));
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No schema graph yet")
                        .size(14.0)
                        .strong()
                        .color(theme::ink()),
                );
                ui.label(
                    RichText::new("Connect and refresh to map tables, columns and relations.")
                        .size(11.5)
                        .color(theme::muted()),
                );
            });
            return;
        }
        let available = ui.available_size();
        let canvas_size = egui::vec2(available.x.max(320.0), available.y.max(260.0));
        let (rect, canvas_response) =
            ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());
        // Pan by dragging and zoom with the wheel over the canvas.
        if canvas_response.dragged() {
            self.schema_pan += canvas_response.drag_delta();
        }
        if canvas_response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.01 {
                let factor = (1.0 + scroll * 0.0012).clamp(0.85, 1.18);
                self.schema_zoom = (self.schema_zoom * factor).clamp(0.35, 2.2);
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(8), theme::canvas());
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0, theme::line()),
            egui::StrokeKind::Inside,
        );
        let zoom = self.schema_zoom;
        let card_w = 236.0_f32 * zoom;
        let header_h = 28.0_f32 * zoom;
        let row_h = 17.0_f32 * zoom;
        let gap_x = 44.0_f32 * zoom;
        let gap_y = 28.0_f32 * zoom;
        let columns = ((visible.len() as f32).sqrt().ceil() as usize).clamp(1, 4);
        let mut positions: Vec<(usize, egui::Rect)> = Vec::with_capacity(visible.len());
        let mut cursor_y = 24.0_f32 * zoom;
        for row in 0..visible.len().div_ceil(columns) {
            let mut max_h = 0.0_f32;
            for col in 0..columns {
                let index = row * columns + col;
                if let Some((table_index, table)) = visible.get(index) {
                    let card_h =
                        header_h + table.columns.len().min(14) as f32 * row_h + 10.0 * zoom;
                    max_h = max_h.max(card_h);
                    let pos = egui::pos2(24.0 * zoom + col as f32 * (card_w + gap_x), cursor_y);
                    let card_rect = egui::Rect::from_min_size(
                        rect.min + egui::vec2(pos.x, pos.y) + self.schema_pan,
                        egui::vec2(card_w, card_h),
                    );
                    positions.push((*table_index, card_rect));
                }
            }
            cursor_y += max_h + gap_y;
        }
        let position_of = |schema: &str, name: &str| -> Option<egui::Rect> {
            positions.iter().find_map(|(index, card_rect)| {
                let table = graph.tables.get(*index)?;
                (table.schema == schema && table.name == name).then_some(*card_rect)
            })
        };
        // Foreign-key edges first, beneath cards.
        for edge in &graph.edges {
            let (Some(from), Some(to)) = (
                position_of(&edge.from_schema, &edge.from_table),
                position_of(&edge.to_schema, &edge.to_table),
            ) else {
                continue;
            };
            if !rect.intersects(from) && !rect.intersects(to) {
                continue;
            }
            let start = egui::pos2(from.right(), from.center().y);
            let end = egui::pos2(to.left(), to.center().y);
            let mid_x = (start.x + end.x) * 0.5;
            let color = theme::blue().gamma_multiply(0.65);
            let stroke = Stroke::new(1.4, color);
            painter.line_segment([start, egui::pos2(mid_x, start.y)], stroke);
            painter.line_segment(
                [egui::pos2(mid_x, start.y), egui::pos2(mid_x, end.y)],
                stroke,
            );
            painter.line_segment([egui::pos2(mid_x, end.y), end], stroke);
            painter.circle_filled(end, 3.0, color);
            if zoom > 0.7 {
                painter.text(
                    egui::pos2(mid_x, (start.y + end.y) * 0.5 - 6.0),
                    Align2::CENTER_CENTER,
                    format!("{}.{}", edge.from_table, edge.from_column),
                    FontId::new(9.0, egui::FontFamily::Monospace),
                    theme::faint(),
                );
            }
        }
        // Cards and hit testing.
        for (table_index, card_rect) in &positions {
            let Some(table) = graph.tables.get(*table_index) else {
                continue;
            };
            let selected = self.schema_selected == Some(*table_index);
            let hovered = rect.intersects(*card_rect) && ui.rect_contains_pointer(*card_rect);
            painter.rect_filled(
                *card_rect,
                CornerRadius::same(6),
                if selected {
                    theme::blue_soft()
                } else if hovered {
                    theme::panel_hi()
                } else {
                    theme::surface()
                },
            );
            painter.rect_stroke(
                *card_rect,
                CornerRadius::same(6),
                Stroke::new(
                    if selected { 1.8 } else { 1.0 },
                    if selected {
                        theme::blue()
                    } else {
                        theme::line_strong()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            painter.text(
                egui::pos2(
                    card_rect.left() + 10.0 * zoom,
                    card_rect.top() + 15.0 * zoom,
                ),
                Align2::LEFT_CENTER,
                format!("{}.{}", table.schema, table.name),
                FontId::new((12.0 * zoom).clamp(8.0, 18.0), egui::FontFamily::Monospace),
                if selected {
                    theme::blue()
                } else {
                    theme::ink()
                },
            );
            let max_rows =
                ((card_rect.height() - header_h - 10.0 * zoom) / row_h).max(0.0) as usize;
            for (row, column) in table.columns.iter().take(max_rows).enumerate() {
                let y = card_rect.top() + header_h + 4.0 * zoom + row as f32 * row_h;
                let name_color = if column.pk {
                    theme::blue()
                } else {
                    theme::ink()
                };
                painter.text(
                    egui::pos2(card_rect.left() + 10.0 * zoom, y),
                    Align2::LEFT_CENTER,
                    format!("{}{}", column.name, if column.pk { " PK" } else { "" }),
                    FontId::new((10.2 * zoom).clamp(7.0, 15.0), egui::FontFamily::Monospace),
                    name_color,
                );
                painter.text(
                    egui::pos2(card_rect.right() - 9.0 * zoom, y),
                    Align2::RIGHT_CENTER,
                    &column.data_type,
                    FontId::new((9.6 * zoom).clamp(6.0, 14.0), egui::FontFamily::Monospace),
                    theme::muted(),
                );
            }
            let response = ui.interact(
                *card_rect,
                ui.make_persistent_id(("schema_graph_card", *table_index)),
                egui::Sense::click(),
            );
            if response.clicked() {
                self.schema_selected = Some(*table_index);
            }
            if response.double_clicked() {
                detail = Some(CatalogNode {
                    id: format!("{}.{}", table.schema, table.name),
                    parent: Some(table.schema.clone()),
                    kind: NodeKind::Table,
                    label: table.name.clone(),
                    has_children: true,
                });
            }
        }
        if let Some(node) = detail {
            self.request_detail(ctx, node);
        }
    }

    fn settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        page_header(
            ui,
            "settings",
            "Settings",
            "Preferences persisted to gui.toml",
            |ui| {
                if card_button(ui, "Help / shortcuts", false).clicked() {
                    self.help_open = true;
                }
                if card_button(ui, "Refresh schema", false).clicked() {
                    self.refresh_schemas(ctx);
                }
                if card_button(ui, "Clear notifications", false).clicked() {
                    self.notifications.clear();
                }
            },
        );
        let mut changed = false;
        let mut theme_changed = false;
        egui::ScrollArea::vertical()
            .id_salt("settings_page")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                surface_card(ui, |ui| {
                    section_label(ui, "APPEARANCE");
                    ui.label(
                        RichText::new("Theme")
                            .size(12.0)
                            .strong()
                            .color(theme::ink()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for (id, label, dark) in theme::theme_presets() {
                            let selected = self.config.theme == *id;
                            let text = format!("{label} ({})", if *dark { "dark" } else { "light" });
                            if ui.selectable_label(selected, text).clicked()
                                && self.config.theme != *id
                            {
                                self.config.theme = (*id).into();
                                theme_changed = true;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Design")
                                .size(11.5)
                                .strong()
                                .color(theme::muted()),
                        );
                        for (name, label) in [
                            ("beacon", "Beacon"),
                            ("atrium", "Atrium"),
                            ("velvet", "Velvet"),
                        ] {
                            let selected = self.config.design == name;
                            if ui.selectable_label(selected, label).clicked() {
                                self.apply_design(name);
                                theme_changed = true;
                                changed = true;
                            }
                        }
                        if ui.button("Import scheme…").clicked() {
                            self.dialog = Some(FileDialog {
                                kind: FileDialogKind::ThemeImport,
                                path: String::new(),
                            });
                        }
                        if self.config.theme == "imported"
                            && ui.button("Clear imported").clicked()
                        {
                            self.config.custom_theme = None;
                            self.config.theme = "nightdock".into();
                            theme::clear_custom_palette();
                            theme_changed = true;
                            changed = true;
                        }
                    });
                    if theme::using_bundled_fonts() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "System fonts were not found — using bundled egui fonts. Install a system UI + mono font for the intended look.",
                            )
                            .size(10.5)
                            .color(theme::amber()),
                        );
                    }
                    changed |= toggle_row(
                        ui,
                        "Compact density",
                        "Tighter spacing and hidden contextual hints",
                        &mut self.config.compact,
                    );
                    ui.add_space(10.0);
                    section_label(ui, "EDITOR");
                    changed |= toggle_row(
                        ui,
                        "Wrap long lines",
                        "Soft-wrap SQL in the editor",
                        &mut self.config.wrap,
                    );
                    changed |= toggle_row(
                        ui,
                        "Autocomplete",
                        "Show suggestion strip while typing",
                        &mut self.config.autocomplete,
                    );
                    changed |= toggle_row(
                        ui,
                        "Confirm dangerous statements",
                        "Prompt before DROP / TRUNCATE / UPDATE·DELETE without WHERE",
                        &mut self.config.confirm_dangerous,
                    );
                    ui.add_space(10.0);
                    section_label(ui, "RESULTS");
                    changed |= toggle_row(
                        ui,
                        "Zebra stripes",
                        "Alternate row background in results",
                        &mut self.grid.zebra,
                    );
                    changed |= toggle_row(
                        ui,
                        "Row numbers",
                        "Sticky row-number gutter in results",
                        &mut self.grid.row_numbers,
                    );
                    ui.add_space(10.0);
                    section_label(ui, "CONNECTION");
                    changed |= toggle_row(
                        ui,
                        "Read-only",
                        "Reject writes client-side; read-only session flag applies on connect",
                        &mut self.config.read_only,
                    );
                    ui.add_space(10.0);
                    section_label(ui, "KEYMAP");
                    ui.horizontal(|ui| {
                        if card_button(ui, "Edit keymap…", false).clicked() {
                            self.keymap_editor = Some(KeymapEditor {
                                selected: 0,
                                capturing: false,
                                message: "select an action, press Capture, then press keys".into(),
                                conflict: None,
                            });
                        }
                        if card_button(ui, "Reset keymap", false).clicked() {
                            self.config.keymap_overrides.clear();
                            changed = true;
                            self.status = "keymap reset to defaults".into();
                        }
                        ui.label(
                            RichText::new(format!(
                                "{} custom binding(s)",
                                self.config.keymap_overrides.len()
                            ))
                            .size(10.5)
                            .color(theme::muted()),
                        );
                    });
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Config file · theme = {} · auto-saves on change",
                            self.config.theme
                        ))
                        .size(10.5)
                        .color(theme::muted()),
                    );
                });
            });
        if theme_changed {
            theme::apply(ctx, &self.config.theme);
            changed = true;
            self.status = format!("theme set to {}", self.config.theme);
        }
        if changed {
            self.config.row_numbers = self.grid.row_numbers;
            self.config.zebra = self.grid.zebra;
            if let Err(error) = self.config.save() {
                self.error = Some(format!("config save failed: {error}"));
            } else {
                self.status = "settings saved".into();
            }
        }
    }

    fn inspector_panel(&mut self, ui: &mut egui::Ui) {
        let doc = self
            .detail_text
            .as_deref()
            .map(detail::parse_detail)
            .unwrap_or_default();
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(320.0)
            .min_size(240.0)
            .max_size(460.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0, theme::line()))
                    .inner_margin(Margin::symmetric(16, 14)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Structure")
                            .size(12.0)
                            .strong()
                            .color(theme::ink()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.detail_text.is_some() && !doc.kind.is_empty() {
                            chip(ui, &doc.kind, theme::blue(), theme::blue_soft());
                        }
                    });
                });
                ui.add_space(8.0);
                let (line, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 1.0),
                    egui::Sense::hover(),
                );
                ui.painter().rect_filled(line, 0.0, theme::line_soft());
                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .id_salt("inspector_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.detail_loading {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new("Loading structure…")
                                        .size(11.5)
                                        .color(theme::muted()),
                                );
                            });
                            return;
                        }
                        if self.detail_text.is_none() {
                            ui.add_space(36.0);
                            ui.vertical_centered(|ui| {
                                ui.label(RichText::new("◫").size(26.0).color(theme::faint()));
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new("Select a table or view")
                                        .size(13.0)
                                        .strong()
                                        .color(theme::ink()),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(
                                        "Pick a relation from the schema tree to inspect its columns, indexes and constraints.",
                                    )
                                    .size(11.0)
                                    .color(theme::muted()),
                                );
                            });
                            return;
                        }
                        render_detail(ui, &doc);
                    });
            });
    }
}

impl eframe::App for PgxApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.render_ui(ui);
    }
}

impl Drop for PgxApp {
    fn drop(&mut self) {
        self.persist_session();
    }
}

impl PgxApp {
    pub fn render_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.drain_events(&ctx);
        self.handle_shortcuts(ui, &ctx);
        if let Some((seconds, started)) = self.watch
            && !self.running
            && started.elapsed() >= Duration::from_secs(u64::from(seconds))
            && let Some(sql) = self.last_run_sql.clone()
        {
            self.watch = Some((seconds, Instant::now()));
            self.execute_sql(&ctx, sql, true);
        }
        let modal_open = self.has_open_modal();
        ui.add_enabled_ui(!modal_open, |ui| {
            self.topbar(ui, &ctx);
            self.status_bar(ui);
            self.activity_rail(ui, &ctx);
            if self.page == Page::Query {
                self.schema_panel(ui, &ctx);
                self.inspector_panel(ui);
            }
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(theme::canvas())
                        .inner_margin(Margin::same(0)),
                )
                .show(ui, |ui| {
                    if self.page == Page::Query {
                        self.page_content(ui, &ctx);
                    } else {
                        egui::Frame::new()
                            .fill(theme::canvas())
                            .inner_margin(Margin::symmetric(26, 20))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.set_min_height(ui.available_height());
                                self.page_content(ui, &ctx);
                            });
                    }
                });
        });
        self.modal_windows(&ctx);
        if self.connecting || self.running {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn compact_connection(label: &str) -> String {
    if label.len() <= 42 {
        return label.to_owned();
    }
    let rest = label
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(label);
    let user = rest.split_once('@').map(|(user, _)| user).unwrap_or("");
    let tail = rest.split_once('@').map(|(_, tail)| tail).unwrap_or(rest);
    let host = tail.split('/').next().unwrap_or(tail);
    let db = tail.split('/').nth(1).unwrap_or("");
    if user.is_empty() {
        format!("{host}/{db}")
    } else {
        format!("{user}@{host}/{db}")
    }
}

fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18))
}

fn toggle_row(ui: &mut egui::Ui, label: &str, hint: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(RichText::new(label).size(12.0).strong().color(theme::ink()));
            ui.label(RichText::new(hint).size(10.5).color(theme::muted()));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.checkbox(value, "").changed() {
                changed = true;
            }
        });
    });
    ui.add_space(4.0);
    changed
}

fn page_glyph(page: Page) -> &'static str {
    match page {
        Page::Query => "▦",
        Page::History => "◷",
        Page::Snippets => "✎",
        Page::Macros => "▶",
        Page::Pinned => "◈",
        Page::Connections => "⇄",
        Page::Schema => "◫",
        Page::Settings => "⚙",
    }
}

fn editor_tab(
    ui: &mut egui::Ui,
    index: usize,
    label: &str,
    selected: bool,
    closable: bool,
) -> (egui::Response, bool) {
    let font = FontId::new(12.5, egui::FontFamily::Proportional);
    let text_width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme::ink())
        .size()
        .x;
    let width = text_width + 22.0 + if closable { 18.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 28.0), egui::Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::same(5), theme::panel_hi());
        painter.rect_stroke(
            rect,
            CornerRadius::same(5),
            Stroke::new(1.0, theme::line()),
            egui::StrokeKind::Inside,
        );
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.left() + 6.0, rect.top() + 1.0),
                egui::pos2(rect.right() - 6.0, rect.top() + 3.0),
            ),
            CornerRadius::same(1),
            theme::blue(),
        );
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::same(5), theme::panel_hi());
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    painter.text(
        egui::pos2(rect.left() + 11.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        if selected {
            theme::ink()
        } else {
            theme::muted()
        },
    );
    let mut closed = false;
    if closable {
        let close_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            egui::vec2(16.0, 16.0),
        );
        let close = ui.interact(
            close_rect,
            ui.make_persistent_id(("close_editor_tab", index)),
            egui::Sense::click(),
        );
        if close.hovered() {
            ui.painter()
                .rect_filled(close_rect, CornerRadius::same(3), theme::blue_soft());
        }
        ui.painter().text(
            close_rect.center(),
            Align2::CENTER_CENTER,
            "×",
            FontId::new(12.5, egui::FontFamily::Proportional),
            if close.hovered() {
                theme::ink()
            } else {
                theme::faint()
            },
        );
        closed = close.clicked();
    }
    (response, closed)
}

fn rail_button(ui: &mut egui::Ui, glyph: &str, label: &str, selected: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(54.0, 46.0), egui::Sense::click());
    let fill = if selected {
        theme::blue_cell()
    } else if response.hovered() {
        theme::panel_hi()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    if selected {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(rect.left(), rect.top() + 9.0),
                egui::vec2(2.0, rect.height() - 18.0),
            ),
            CornerRadius::same(1),
            theme::blue(),
        );
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let icon_color = if selected {
        theme::blue()
    } else if response.hovered() {
        theme::ink()
    } else {
        theme::muted()
    };
    ui.painter().text(
        egui::pos2(rect.center().x, rect.top() + 16.0),
        Align2::CENTER_CENTER,
        glyph,
        FontId::new(16.5, egui::FontFamily::Monospace),
        icon_color,
    );
    let rail_label = if label == "Connections" {
        "Connect"
    } else {
        label
    };
    ui.painter().text(
        egui::pos2(rect.center().x, rect.bottom() - 11.0),
        Align2::CENTER_CENTER,
        rail_label,
        FontId::new(9.5, egui::FontFamily::Proportional),
        if selected {
            theme::ink()
        } else {
            theme::faint()
        },
    );
    response.on_hover_text(label)
}

fn toolbar_button(ui: &mut egui::Ui, text: &str, accent: bool) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).size(12.0).color(if accent {
            theme::amber()
        } else {
            theme::muted()
        }))
        .fill(if accent {
            theme::panel_hi()
        } else {
            theme::surface()
        })
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(5)),
    )
}

fn page_header(
    ui: &mut egui::Ui,
    eyebrow: &str,
    title: &str,
    subtitle: &str,
    right: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.0;
                ui.label(RichText::new(title).size(22.0).strong().color(theme::ink()));
                if !eyebrow.is_empty() {
                    egui::Frame::new()
                        .fill(theme::blue_soft())
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(eyebrow)
                                    .size(9.5)
                                    .strong()
                                    .color(theme::blue()),
                            );
                        });
                }
            });
            ui.label(RichText::new(subtitle).size(12.0).color(theme::muted()));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            right(ui);
        });
    });
    ui.add_space(10.0);
    let (line, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(line, 0.0, theme::line());
    ui.add_space(12.0);
}

fn surface_card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::surface())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(16, 13))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui);
        });
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            RichText::new(text)
                .size(10.5)
                .strong()
                .color(theme::muted()),
        );
        let (line, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().rect_filled(line, 0.0, theme::line_soft());
    });
    ui.add_space(5.0);
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(9.5).strong().color(theme::muted()));
    ui.add_space(2.0);
}

fn text_field(ui: &mut egui::Ui, value: &mut String, hint: &str, width: f32) -> egui::Response {
    egui::Frame::new()
        .fill(theme::canvas())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(9, 5))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(value)
                    .hint_text(hint)
                    .frame(egui::Frame::NONE)
                    .desired_width(width),
            )
        })
        .inner
}

fn code_field(ui: &mut egui::Ui, value: &mut String, rows: usize, width: f32) -> egui::Response {
    egui::Frame::new()
        .fill(theme::canvas())
        .stroke(Stroke::new(1.0, theme::line()))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(value)
                    .code_editor()
                    .frame(egui::Frame::NONE)
                    .desired_rows(rows)
                    .desired_width(width),
            )
        })
        .inner
}

fn chip(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(9.5).strong().color(fg));
        });
}

fn card_button(ui: &mut egui::Ui, text: &str, danger: bool) -> egui::Response {
    let fg = if danger { theme::red() } else { theme::ink() };
    let fill = if danger {
        theme::danger_bg()
    } else {
        theme::panel_hi()
    };
    let stroke = if danger {
        theme::danger_line()
    } else {
        theme::line()
    };
    ui.add(
        egui::Button::new(RichText::new(text).size(10.5).color(fg))
            .fill(fill)
            .stroke(Stroke::new(1.0, stroke))
            .corner_radius(CornerRadius::same(4)),
    )
}

fn list_row(
    ui: &mut egui::Ui,
    id_source: impl std::hash::Hash + std::fmt::Debug,
    selected: bool,
    add: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    let response = egui::Frame::new()
        .fill(if selected {
            theme::blue_soft()
        } else {
            theme::surface()
        })
        .stroke(Stroke::new(
            1.0,
            if selected {
                theme::line_strong()
            } else {
                theme::line_soft()
            },
        ))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(11, 9))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui);
        });
    if selected {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(
                    response.response.rect.left(),
                    response.response.rect.top() + 5.0,
                ),
                egui::vec2(2.0, response.response.rect.height() - 10.0),
            ),
            CornerRadius::same(1),
            theme::blue(),
        );
    }
    ui.interact(
        response.response.rect,
        ui.make_persistent_id(id_source),
        egui::Sense::click(),
    )
}

fn empty_state(ui: &mut egui::Ui, glyph: &str, title: &str, body: &str) {
    egui::Frame::new()
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::line_soft()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(24, 26))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(glyph).size(22.0).color(theme::blue()));
                ui.add_space(6.0);
                ui.label(RichText::new(title).size(13.0).strong().color(theme::ink()));
                ui.add_space(2.0);
                ui.label(RichText::new(body).size(11.5).color(theme::muted()));
            });
        });
}

fn relative_age(at: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(at);
    let secs = now.saturating_sub(at);
    if secs < 60 {
        "just now".into()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

fn kind_rank(kind: &NodeKind) -> u8 {
    match kind {
        NodeKind::Table | NodeKind::View | NodeKind::MatView => 0,
        NodeKind::Sequence => 1,
        NodeKind::Function => 2,
        NodeKind::Type => 3,
        NodeKind::Column => 4,
        NodeKind::Index => 5,
        NodeKind::Constraint => 6,
        NodeKind::Trigger => 7,
        NodeKind::Schema => 8,
    }
}

fn node_icon(kind: &NodeKind) -> &'static str {
    match kind {
        NodeKind::Schema => "◫",
        NodeKind::Table => "▤",
        NodeKind::View => "◇",
        NodeKind::MatView => "◆",
        NodeKind::Column => "•",
        NodeKind::Index => "≡",
        NodeKind::Constraint => "!",
        NodeKind::Trigger => "⚡",
        NodeKind::Function => "ƒ",
        NodeKind::Sequence => "#",
        NodeKind::Type => "T",
    }
}

fn connection_matches_config(config: &ConnectionConfig, entry: &SavedConnection) -> bool {
    config.host == entry.host
        && config.port == entry.port
        && config.user == entry.user
        && config.dbname == entry.dbname
}

fn is_relation(kind: &NodeKind) -> bool {
    matches!(kind, NodeKind::Table | NodeKind::View | NodeKind::MatView)
}

fn saved_from_config(
    name: &str,
    config: &ConnectionConfig,
) -> Result<pgx_db::connections::SavedConnection, String> {
    pgx_db::connections::SavedConnection::new(
        name,
        &config.host,
        config.port,
        &config.user,
        config.password.clone(),
        &config.dbname,
        config.sslmode,
    )
}

fn truncate_to_width(ui: &egui::Ui, value: &str, font: FontId, max_width: f32) -> String {
    let width = |ui: &egui::Ui, text: &str| {
        ui.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(text.to_owned(), font.clone(), theme::white())
                .size()
                .x
        })
    };
    if width(ui, value) <= max_width {
        return value.to_owned();
    }
    let chars: Vec<char> = value.chars().collect();
    let mut low = 0usize;
    let mut high = chars.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if width(ui, &candidate) <= max_width {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let mut out: String = chars[..low].iter().collect();
    out.push('…');
    out
}

fn trailing_prefix(before: &str) -> String {
    before
        .chars()
        .rev()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_' || *ch == '"' || *ch == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

fn insert_text_at_cursor(sql: &mut String, cursor: &mut usize, text: &str) {
    let mut chars: Vec<char> = sql.chars().collect();
    let at = (*cursor).min(chars.len());
    let inserted: Vec<char> = text.chars().collect();
    let count = inserted.len();
    chars.splice(at..at, inserted);
    *sql = chars.into_iter().collect();
    *cursor = at + count;
}

fn sql_layouter(ui: &egui::Ui, text: &str, wrap_width: f32, wrap: bool) -> Arc<egui::text::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = if wrap { wrap_width } else { f32::INFINITY };
    let font = FontId::new(12.5, egui::FontFamily::Monospace);
    let tokens = lex(text);
    let mut cursor = 0usize;
    for token in tokens {
        if token.start > cursor {
            job.append(
                &text[cursor..token.start],
                0.0,
                egui::TextFormat {
                    font_id: font.clone(),
                    color: theme::ink(),
                    ..Default::default()
                },
            );
        }
        let color = match token.kind {
            TokenKind::Whitespace => theme::ink(),
            TokenKind::Keyword => theme::blue(),
            TokenKind::String => theme::string(),
            TokenKind::Number => theme::purple(),
            TokenKind::Comment => theme::comment(),
            TokenKind::Function => theme::teal(),
            TokenKind::Identifier => theme::ink(),
            TokenKind::Punctuation => theme::muted(),
        };
        let mut format = egui::TextFormat {
            font_id: font.clone(),
            color,
            ..Default::default()
        };
        if token.kind == TokenKind::Comment {
            format.italics = true;
        }
        job.append(&text[token.start..token.end], 0.0, format);
        cursor = token.end;
    }
    if cursor < text.len() {
        job.append(
            &text[cursor..],
            0.0,
            egui::TextFormat {
                font_id: font,
                color: theme::ink(),
                ..Default::default()
            },
        );
    }
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn render_detail(ui: &mut egui::Ui, doc: &DetailDoc) {
    let (title, schema) = doc.title_and_schema();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if !schema.is_empty() {
            ui.label(
                RichText::new(&schema)
                    .monospace()
                    .size(9.5)
                    .color(theme::blue()),
            );
            ui.label(RichText::new("/").size(10.0).color(theme::faint()));
        }
        ui.label(RichText::new(title).size(16.0).strong().color(theme::ink()));
    });
    if let Some(size) = &doc.total_size {
        ui.label(
            RichText::new(format!("size {size}"))
                .monospace()
                .size(9.5)
                .color(theme::faint()),
        );
    }
    ui.add_space(12.0);
    section_label(ui, &format!("Columns · {}", doc.columns.len()));
    for (index, column) in doc.columns.iter().enumerate() {
        let column_type = column
            .fields
            .iter()
            .find(|(label, _)| label == "type")
            .map(|(_, value)| value.clone());
        let not_null = column
            .fields
            .iter()
            .any(|(label, value)| label == "null" && value == "not null");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new(&column.name)
                    .monospace()
                    .size(12.5)
                    .strong()
                    .color(theme::ink()),
            );
            if doc.is_primary_key(&column.name) {
                ember_chip(ui, "PK", theme::amber(), theme::panel_hi());
            }
            if not_null {
                ember_chip(ui, "not null", theme::teal(), theme::teal_soft());
            } else {
                ember_chip(ui, "nullable", theme::faint(), theme::panel_hi());
            }
            if let Some(value) = column_type {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(value)
                            .monospace()
                            .size(10.0)
                            .color(theme::blue()),
                    );
                });
            }
        });
        for (label, value) in &column.fields {
            if label == "type" || label == "null" {
                continue;
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_sized(
                    [44.0, 15.0],
                    egui::Label::new(
                        RichText::new(label)
                            .monospace()
                            .size(10.0)
                            .color(theme::faint()),
                    ),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(value)
                            .monospace()
                            .size(11.0)
                            .color(theme::muted()),
                    )
                    .wrap(),
                );
            });
        }
        if index + 1 < doc.columns.len() {
            ui.add_space(6.0);
            let (line, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
            ui.painter().rect_filled(line, 0.0, theme::line_soft());
            ui.add_space(6.0);
        }
    }
    if !doc.indexes.is_empty() {
        ui.add_space(10.0);
        section_label(ui, &format!("Indexes · {}", doc.indexes.len()));
        for index in &doc.indexes {
            egui::Frame::new()
                .fill(theme::canvas())
                .stroke(Stroke::new(1.0, theme::line_soft()))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(index)
                                .monospace()
                                .size(9.5)
                                .color(theme::muted()),
                        )
                        .wrap(),
                    );
                });
            ui.add_space(4.0);
        }
    }
    if !doc.constraints.is_empty() {
        ui.add_space(8.0);
        section_label(ui, &format!("Constraints · {}", doc.constraints.len()));
        for constraint in &doc.constraints {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("•").size(10.0).color(theme::blue()));
                ui.add(
                    egui::Label::new(
                        RichText::new(constraint)
                            .monospace()
                            .size(10.0)
                            .color(theme::muted()),
                    )
                    .wrap(),
                );
            });
            ui.add_space(3.0);
        }
    }
}

fn ember_chip(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(8.5).strong().color(fg));
        });
}

fn format_sets_text(sets: &[ResultSet]) -> String {
    let mut out = String::new();
    for set in sets {
        if !set.columns.is_empty() {
            out.push_str(&set.columns.join(" | "));
            out.push('\n');
            for row in &set.rows {
                out.push_str(
                    &row.iter()
                        .map(|cell| cell.clone().unwrap_or_else(|| "NULL".into()))
                        .collect::<Vec<_>>()
                        .join(" | "),
                );
                out.push('\n');
            }
        } else {
            out.push_str(&set.command_tag);
            out.push('\n');
        }
    }
    out
}

fn line_col(sql: &str, cursor: usize) -> (usize, usize) {
    let mut line = 1usize;
    let mut col = 1usize;
    for ch in sql.chars().take(cursor) {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn infer_table(sql: &str) -> Option<String> {
    let lower = sql.to_lowercase();
    for keyword in [" from ", " update ", " into "] {
        if let Some(index) = lower.rfind(keyword) {
            let rest = &sql[index + keyword.len()..];
            let name = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_matches(|ch: char| matches!(ch, ';' | ',' | '(' | ')' | '"' | '\''));
            if !name.is_empty() && !name.eq_ignore_ascii_case("select") {
                return Some(name.to_owned());
            }
        }
    }
    None
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.trim_matches('"').replace('"', "\"\""))
}

fn quote_table_ref(table: &str) -> String {
    table
        .split('.')
        .map(|part| quote_ident(part.trim()))
        .collect::<Vec<_>>()
        .join(".")
}

fn sql_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn snippet_placeholders(template: &str) -> Vec<String> {
    let mut names = Vec::new();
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
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            && !names.iter().any(|existing| existing == name)
        {
            names.push(name.to_owned());
        }
        rest = &after[end + 1..];
    }
    names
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
            && let Some(from_pos) = lowers.iter().position(|token| token == "from")
        {
            for index in select_pos + 1..from_pos {
                let token = &tokens[index];
                let lower = &lowers[index];
                if lower == "as" {
                    continue;
                }
                if KEYWORDS.contains(&lower.as_str()) || token == "*" {
                    continue;
                }
                let cleaned = token
                    .trim_matches(|ch: char| matches!(ch, ';' | ',' | '(' | ')' | '"'))
                    .to_owned();
                if !cleaned.is_empty() {
                    push_unique(&mut columns, cleaned);
                }
            }
        }
    }
    (tables, columns)
}

fn pick_sql_text(
    sql: &str,
    selection: Option<(usize, usize)>,
    cursor: usize,
    whole: bool,
) -> String {
    if whole {
        return sql.to_owned();
    }
    if let Some((start, end)) = selection {
        let slice: String = sql
            .chars()
            .skip(start)
            .take(end.saturating_sub(start))
            .collect();
        if !slice.trim().is_empty() {
            return slice;
        }
    }
    let statements = splitter::split(sql);
    if statements.is_empty() {
        return sql.to_owned();
    }
    statements
        .iter()
        .find(|statement| {
            let end = statement.start + statement.sql.chars().count();
            cursor >= statement.start && cursor <= end
        })
        .or_else(|| statements.last())
        .map(|statement| statement.sql.clone())
        .unwrap_or_else(|| sql.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{
        Page, PgxApp, infer_table, lineage_of, parse_binding, pick_sql_text, snippet_placeholders,
    };
    use eframe::egui;

    #[test]
    fn renders_every_page_headless() {
        let ctx = eframe::egui::Context::default();
        let mut app = PgxApp::new_with_ctx(&ctx);
        let mut raw = eframe::egui::RawInput {
            screen_rect: Some(eframe::egui::Rect::from_min_size(
                eframe::egui::Pos2::ZERO,
                eframe::egui::vec2(1360.0, 860.0),
            )),
            ..Default::default()
        };
        let mut time = 0.0;
        for page in Page::ALL {
            app.page = page;
            for _ in 0..2 {
                time += 0.016;
                raw.time = Some(time);
                let mut out = ctx.run_ui(raw.clone(), |ui| app.render_ui(ui));
                assert!(!out.shapes.is_empty(), "page {page:?} rendered no shapes");
                out.textures_delta.clear();
            }
        }
    }

    #[test]
    fn selection_statement_and_whole_buffer_paths_work() {
        let sql = "select 1;\nselect 2;\nselect 3;";
        assert_eq!(pick_sql_text(sql, Some((10, 18)), 10, false), "select 2");
        let cursor = sql.find("select 2").unwrap();
        assert_eq!(pick_sql_text(sql, None, cursor, false), "select 2;");
        assert_eq!(pick_sql_text(sql, None, 0, true), sql);
    }

    #[test]
    fn modal_cancel_closes_topmost_only() {
        let ctx = eframe::egui::Context::default();
        let mut app = PgxApp::new_with_ctx(&ctx);
        app.pending_confirm = Some(("DROP TABLE x".into(), "DROP".into()));
        app.help_open = true;
        assert!(app.has_open_modal());
        app.cancel_top_modal();
        assert!(!app.help_open);
        assert!(app.pending_confirm.is_some());
        app.cancel_top_modal();
        assert!(app.pending_confirm.is_none());
        assert!(!app.has_open_modal());
    }

    #[test]
    fn snippet_placeholders_find_unique_names() {
        assert_eq!(
            snippet_placeholders("select * from {table} where id = {id} and x = '{table}'"),
            vec!["table".to_owned(), "id".to_owned()]
        );
        assert!(snippet_placeholders("select 1").is_empty());
    }

    #[test]
    fn gui_binding_parser_handles_modifiers_and_keys() {
        let parsed = parse_binding("Ctrl+Shift+F").expect("binding");
        assert!(parsed.0.command || parsed.0.ctrl);
        assert!(parsed.0.shift);
        assert_eq!(parsed.1, egui::Key::F);
        assert!(parse_binding("Bogus+Nope").is_none());
    }

    #[test]
    fn infers_table_and_lineage() {
        assert_eq!(
            infer_table("select * from public.users where id = 1"),
            Some("public.users".into())
        );
        let (tables, columns) =
            lineage_of("select id, name from public.users u join orders o on true");
        assert!(tables.contains(&"public.users".to_owned()));
        assert!(tables.contains(&"orders".to_owned()));
        assert!(columns.contains(&"id".to_owned()));
    }
}
