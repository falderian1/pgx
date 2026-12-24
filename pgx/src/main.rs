mod action;
mod cli;
mod config;
mod event;
mod guard;
#[cfg(test)]
mod tui_tests;

use action::{Action, AppState};
use anyhow::Result;
use config::Config;
use crossterm::{
    cursor::Show,
    event::{
        self as ct_event, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste,
        EnableMouseCapture, Event, KeyEventKind,
    },
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use pgx_db::{
    config::ConnectionConfig,
    exec::{DbConnection, DbEvent},
    export::append_sets_to_file,
    meta,
    result::ResultSet,
};
use pgx_ui::{
    command, editor,
    layout::{Pane, compute},
    results, status,
    theme::Theme,
    tree, which_key,
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM},
    iterator::Signals,
};
use std::{
    env, io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

type TerminalBackend = CrosstermBackend<io::Stdout>;

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste,
            Show
        );
    }
}

/// Result of a background connection attempt.
struct ConnectOutcome {
    result: Result<(DbConnection, ConnectionConfig), String>,
    prefix: String,
    reconnect: bool,
    generation: u64,
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

/// Sends DB events tagged with their connection session so results from an
/// old connection can never leak into a newly connected session.
#[derive(Clone)]
struct EventSender {
    session: u64,
    tx: mpsc::UnboundedSender<(u64, DbEvent)>,
}

impl EventSender {
    fn send(&self, event: DbEvent) -> bool {
        self.tx.send((self.session, event)).is_ok()
    }
}

const MAX_INCLUDE_DEPTH: usize = 16;

#[allow(clippy::too_many_arguments)]
fn run_included_script<'a>(
    connection: Option<&'a DbConnection>,
    config: Option<&'a ConnectionConfig>,
    vars: &'a mut pgx_db::meta::Vars,
    sender: &'a EventSender,
    path: &'a str,
    output_target: &'a mut Option<std::path::PathBuf>,
    last_sets: &'a mut Vec<ResultSet>,
    last_error: &'a mut Option<String>,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        if depth >= MAX_INCLUDE_DEPTH {
            *last_error = Some(format!(
                "\\i nesting too deep (max {MAX_INCLUDE_DEPTH}): {path}"
            ));
            return;
        }
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                *last_error = Some(format!("cannot read {path}: {error}"));
                return;
            }
        };
        for line in meta::parse_with_vars(&text, &vars.as_map()) {
            let outcome = meta::commands::execute(connection, &line, config, vars).await;
            match outcome {
                meta::commands::Outcome::Rows(sets) => {
                    if let Some(target) = output_target.as_ref()
                        && let Err(error) =
                            append_sets_to_file(target, &sets, pset_export_format(vars))
                    {
                        *last_error = Some(error);
                    }
                    *last_sets = sets;
                }
                meta::commands::Outcome::Text(text) => {
                    if let Some(target) = output_target.as_ref()
                        && let Err(error) = append_text_to_file(target, &text)
                    {
                        *last_error = Some(error);
                    }
                    *last_sets = text_result(&text);
                }
                meta::commands::Outcome::Message(text) => {
                    *last_sets = text_result(&text);
                }
                meta::commands::Outcome::Expanded(value) => {
                    let _ = sender.send(DbEvent::SetExpanded(value));
                }
                meta::commands::Outcome::Include(nested) => {
                    run_included_script(
                        connection,
                        config,
                        vars,
                        sender,
                        &nested,
                        output_target,
                        last_sets,
                        last_error,
                        depth + 1,
                    )
                    .await;
                }
                meta::commands::Outcome::Output(next) => {
                    *output_target = next.map(std::path::PathBuf::from);
                    if let Some(target) = output_target.as_ref()
                        && let Err(error) = truncate_output(target)
                    {
                        *last_error = Some(error);
                        *output_target = None;
                    }
                    let label = match output_target.as_ref() {
                        Some(path) => format!("output → {}", path.display()),
                        None => "output → stdout".to_owned(),
                    };
                    *last_sets = text_result(&label);
                }
                meta::commands::Outcome::Error(message) => *last_error = Some(message),
                _ => {}
            }
        }
    })
}

/// Connect without blocking the UI thread, with a bounded timeout and
/// human-readable server errors (auth failure, missing database, refused).
async fn connect_task(
    config: ConnectionConfig,
    read_only: bool,
) -> Result<(DbConnection, ConnectionConfig), String> {
    let connection =
        match tokio::time::timeout(CONNECT_TIMEOUT, DbConnection::connect(&config)).await {
            Ok(Ok(connection)) => connection,
            Ok(Err(error)) => return Err(error.message()),
            Err(_) => {
                return Err(format!(
                    "connection timed out after {}s",
                    CONNECT_TIMEOUT.as_secs()
                ));
            }
        };
    if read_only {
        match tokio::time::timeout(Duration::from_secs(5), connection.set_read_only()).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                return Err(format!("read-only setup failed: {}", error.message()));
            }
            Err(_) => return Err("read-only setup timed out".into()),
        }
    }
    Ok((connection, config))
}

fn spawn_connect(
    tx: &mpsc::UnboundedSender<ConnectOutcome>,
    config: ConnectionConfig,
    read_only: bool,
    prefix: impl Into<String>,
    reconnect: bool,
    generation: u64,
) -> tokio::task::JoinHandle<()> {
    let tx = tx.clone();
    let prefix = prefix.into();
    tokio::spawn(async move {
        let result = connect_task(config, read_only).await;
        let _ = tx.send(ConnectOutcome {
            result,
            prefix,
            reconnect,
            generation,
        });
    })
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match real_main().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pgx: {error:#}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn real_main() -> Result<()> {
    install_panic_hook();
    let terminated = install_signal_hook();
    let config = Config::load();

    let args: Vec<String> = env::args().skip(1).collect();
    if let Some(cli_run) = cli::parse_args(&args).map_err(anyhow::Error::msg)? {
        cli::run(cli_run).await?;
        return Ok(());
    }
    let cli_read_only = args.iter().any(|arg| arg == "--read-only") || config.read_only;
    let explicit_url = positional_url(&args);
    let saved_connections = pgx_db::connections::Connections::default_path()
        .map(|path| pgx_db::connections::Connections::load(&path))
        .unwrap_or_default();
    let use_startup_picker = explicit_url.is_none() && !saved_connections.is_empty();
    let mut connection_config = match explicit_url {
        Some(url) => ConnectionConfig::from_url(url)?,
        None => ConnectionConfig::from_env_checked()?,
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<(u64, DbEvent)>();
    let (connect_tx, mut connect_rx) = mpsc::unbounded_channel::<ConnectOutcome>();
    let (read_only_tx, mut read_only_rx) = mpsc::unbounded_channel::<Result<(), String>>();
    let mut session: u64 = 1;
    let mut connect_generation: u64 = 0;
    let mut connect_handle: Option<tokio::task::JoinHandle<()>> = None;
    let mut copy_handle: Option<tokio::task::JoinHandle<()>> = None;
    let mut db: Option<DbConnection> = None;
    let mut connecting = !use_startup_picker;
    if !use_startup_picker {
        connect_generation = connect_generation.wrapping_add(1);
        connect_handle = Some(spawn_connect(
            &connect_tx,
            connection_config.clone(),
            cli_read_only,
            "connect failed",
            false,
            connect_generation,
        ));
    }

    let mut state = AppState {
        config_path: Config::path(),
        layout: pgx_ui::layout::LayoutState {
            tree_width: config.tree_width,
            editor_height: config.editor_height,
            ..Default::default()
        },
        confirm_dangerous: config.confirm_dangerous,
        grid: pgx_ui::results::GridState {
            zebra: config.zebra,
            show_rownums: config.row_numbers,
            ..Default::default()
        },
        casual_editing: config.casual,
        last_connection: config.last_connection.clone(),
        column_widths: config.column_widths.clone(),
        custom_theme: config.custom_theme.clone(),
        sessions: config.sessions.clone(),
        recent_export_dirs: config.recent_export_dirs.clone(),
        recent_files: config.recent_files.clone(),
        keymap_overrides: config.keymap_overrides.clone(),
        syntax_hints: config.syntax_hints,
        connect_label: connection_config.masked(),
        ..AppState::default()
    };
    state.rebuild_keymap();
    if let Some(macros_path) = pgx_db::macros::Macros::default_path() {
        state.macros = pgx_db::macros::Macros::load(&macros_path);
        state.macros_path = Some(macros_path);
    }
    // History and snippets load off the event loop before the UI starts;
    // both are small files and failures degrade to empty state.
    if let Some(path) = state.history_path.clone() {
        state.history = pgx_db::history::History::load(&path);
    }
    if let Some(path) = pgx_db::snippets::Snippets::default_path() {
        state.snippets = pgx_db::snippets::Snippets::load(&path);
        state.snippets_path = Some(path);
    }
    if let Some(path) = state.connections_path.clone() {
        state.connections = pgx_db::connections::Connections::load(&path);
    }
    if use_startup_picker {
        state.reduce(Action::PickerOpenStartup);
    }
    // --read-only: server-side enforcement is applied by the background
    // connect task; failure is reported instead of silently running writable.
    if cli_read_only {
        state.read_only = true;
    }
    // NOTIFY listener state: receiver + task, started on :listen. The task
    // is aborted when a new :listen replaces it.
    let mut notify_rx: Option<tokio::sync::mpsc::UnboundedReceiver<pgx_db::notify::Notification>> =
        None;
    let mut notify_task: Option<tokio::task::JoinHandle<()>> = None;
    state.status_message = if use_startup_picker {
        "choose a connection".into()
    } else {
        "connecting...".into()
    };
    state.connecting = !use_startup_picker;
    state.connect_started = (!use_startup_picker).then(std::time::Instant::now);
    let theme = if config.theme == "custom" {
        config.custom_theme.clone().unwrap_or_default()
    } else {
        Theme::builtin(&config.theme)
    };
    state.theme = theme.clone();
    state.theme_name = config.theme.clone();

    enable_raw_mode()?;
    let _guard = TerminalGuard;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let backend = TerminalBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    if let Ok(size) = terminal.size() {
        state.term_size = (size.width, size.height);
    }
    let mut clipboard = arboard::Clipboard::new().ok();
    let mut reconnect_tick = std::time::Instant::now();
    let mut spinner_step = u64::MAX;

    while !terminated.load(Ordering::SeqCst) && !state.quit {
        if state.connection_lost && !connecting {
            if reconnect_tick.elapsed() >= std::time::Duration::from_secs(1) {
                reconnect_tick = std::time::Instant::now();
                state.reduce(Action::ReconnectTick);
            }
        } else {
            reconnect_tick = std::time::Instant::now();
        }
        while let Ok((event_session, event)) = rx.try_recv() {
            if event_session != session {
                continue;
            }
            let disconnected = matches!(event, DbEvent::Disconnected);
            state.reduce(Action::DbEvent(event));
            if disconnected {
                if let Some(task) = notify_task.take() {
                    task.abort();
                }
                notify_rx = None;
                session = session.wrapping_add(1);
            }
        }
        while let Ok(outcome) = connect_rx.try_recv() {
            if outcome.generation != connect_generation {
                continue;
            }
            connecting = false;
            connect_handle = None;
            state.connecting = false;
            state.connect_started = None;
            state.pending_cancel_connect = false;
            match outcome.result {
                Ok((connection, config)) => {
                    if let Some(old) = db.as_ref() {
                        old.cancel();
                    }
                    if let Some(task) = notify_task.take() {
                        task.abort();
                    }
                    notify_rx = None;
                    session = session.wrapping_add(1);
                    connection_config = config;
                    db = Some(connection);
                    let label = connection_config.masked();
                    let identity = connection_config.identity();
                    state.reduce(Action::DbEvent(DbEvent::Connected { label, identity }));
                    if state.read_only {
                        state.status_message = "connected (read-only)".into();
                    }
                }
                Err(message) => {
                    let text = format!("{}: {}", outcome.prefix, message);
                    state.status_message = text.clone();
                    state.toasts.show(&text, 30);
                    if outcome.reconnect {
                        state.connection_lost = true;
                        state.reconnect_remaining = 5;
                    }
                    state.dirty = true;
                }
            }
        }

        if let Some(text) = state.pending_edit.take() {
            let path = env::temp_dir().join(format!("pgx-edit-{}.sql", std::process::id()));
            let _ = disable_raw_mode();
            let _ = execute!(
                io::stdout(),
                LeaveAlternateScreen,
                DisableMouseCapture,
                DisableBracketedPaste,
                Show
            );
            let outcome = external_editor_roundtrip(&text, &path);
            let _ = enable_raw_mode();
            let _ = execute!(
                io::stdout(),
                EnterAlternateScreen,
                EnableMouseCapture,
                EnableBracketedPaste
            );
            let _ = terminal.clear();
            match outcome {
                Ok(Some(edited)) => state.reduce(Action::ReplaceBuffer(edited)),
                Ok(None) => state.status_message = "editor closed without changes".into(),
                Err(message) => state.status_message = format!("edit failed: {message}"),
            }
            state.dirty = true;
        }

        if state.connecting {
            let step = state
                .connect_started
                .map(|started| (started.elapsed().as_millis() / 120) as u64)
                .unwrap_or(0);
            if step != spinner_step {
                spinner_step = step;
                state.dirty = true;
            }
        } else {
            spinner_step = u64::MAX;
        }
        if state.dirty {
            terminal.draw(|frame| draw(frame, &state))?;
            state.dirty = false;
        }

        let poll_ms = if notify_rx.is_some() || state.connecting {
            50
        } else {
            200
        };
        if ct_event::poll(Duration::from_millis(poll_ms))? {
            let event = ct_event::read()?;
            if matches!(
                &event,
                Event::Key(key) if key.kind == KeyEventKind::Press
            ) || matches!(
                &event,
                Event::Mouse(_) | Event::Resize(_, _) | Event::Paste(_)
            ) {
                let size = terminal.size()?;
                let area = Rect::new(0, 0, size.width, size.height);
                state.term_size = (size.width, size.height);
                let rects = compute(area, &state.layout);
                // Read the click position before the event is consumed, so
                // the reducer below sees the *previous* click while detecting
                // a double click.
                let click = match &event {
                    Event::Mouse(mouse)
                        if matches!(
                            mouse.kind,
                            ct_event::MouseEventKind::Down(ct_event::MouseButton::Left)
                        ) =>
                    {
                        Some((mouse.column, mouse.row))
                    }
                    _ => None,
                };
                let actions = event::from_event(event, &state, &rects, (size.width, size.height));
                if let Some((column, row)) = click {
                    // Remember the click so the next one can be detected as a
                    // double click; a double click clears the slot so a third
                    // click starts a new pair.
                    let repeated = state.last_click.is_some_and(|(at, x, y)| {
                        at.elapsed() < std::time::Duration::from_millis(400)
                            && x == column
                            && y == row
                    });
                    state.last_click = if repeated {
                        None
                    } else {
                        Some((std::time::Instant::now(), column, row))
                    };
                }
                for action in actions {
                    if matches!(action, Action::ForcePanic) {
                        panic!("forced panic test");
                    }
                    if matches!(action, Action::CancelQuery)
                        && let Some(connection) = db.as_ref()
                    {
                        connection.cancel();
                    }
                    if matches!(action, Action::Reconnect) {
                        state.reduce(action);
                        continue;
                    }
                    state.reduce(action);
                }
                if let Some(clipboard_text) = state.pending_clipboard.take()
                    && !clipboard_text.is_empty()
                {
                    // Prefer wl-copy on Wayland, then arboard for local X11,
                    // then OSC 52 for SSH sessions with no clipboard daemon.
                    let copied = (wayland_session() && wl_copy(&clipboard_text))
                        || clipboard
                            .as_mut()
                            .is_some_and(|clip| clip.set_text(clipboard_text.clone()).is_ok());
                    if !copied {
                        osc52_copy(&clipboard_text);
                    }
                }
            }
        }

        if state.pending_cancel {
            state.pending_cancel = false;
            if let Some(connection) = db.as_ref() {
                connection.cancel();
            }
        }

        if let Some(channels) = state.pending_listen.take() {
            match pgx_db::notify::start(&connection_config, &channels) {
                Ok((receiver, task)) => {
                    if let Some(previous) = notify_task.take() {
                        previous.abort();
                    }
                    notify_rx = Some(receiver);
                    notify_task = Some(task);
                    state.status_message = format!("listening on {}", channels.join(", "));
                    state.dirty = true;
                }
                Err(error) => {
                    state.status_message = format!("listen failed: {error}");
                    state.dirty = true;
                }
            }
        }

        if let Some(receiver) = notify_rx.as_mut() {
            while let Ok(notification) = receiver.try_recv() {
                state.reduce(Action::DbEvent(DbEvent::Notify {
                    channel: notification.channel,
                    payload: notification.payload,
                }));
            }
        }

        if let Some(connection) = db.as_ref() {
            for notice in connection.drain_notices() {
                state.reduce(Action::DbEvent(DbEvent::Notice {
                    severity: notice.severity,
                    message: notice.message,
                }));
            }
        }

        tick_toasts(&mut state);

        while let Ok(result) = read_only_rx.try_recv() {
            if let Err(error) = result {
                state.read_only = true;
                state.status_message = format!("read-only server failed: {error}");
                state.dirty = true;
            }
        }
        if let Some(read_only) = state.pending_read_only.take()
            && let Some(connection) = db.clone()
        {
            let tx = read_only_tx.clone();
            tokio::spawn(async move {
                let _ = tx.send(apply_server_read_only(&connection, read_only).await);
            });
        }

        if state.pending_cancel_connect {
            state.pending_cancel_connect = false;
            if connecting {
                if let Some(task) = connect_handle.take() {
                    task.abort();
                }
                connect_generation = connect_generation.wrapping_add(1);
                connecting = false;
                state.connecting = false;
                state.connect_started = None;
                state.connect_label.clear();
                state.status_message = "connect cancelled".into();
                state.dirty = true;
            }
        }

        if state.pending_reconnect {
            state.pending_reconnect = false;
            if connecting {
                state.status_message = "connect already in progress".into();
                state.dirty = true;
            } else {
                connecting = true;
                connect_generation = connect_generation.wrapping_add(1);
                let config = connection_config.clone();
                let read_only = state.read_only;
                state.connecting = true;
                state.connect_started = Some(std::time::Instant::now());
                state.connect_label = config.masked();
                connect_handle = Some(spawn_connect(
                    &connect_tx,
                    config,
                    read_only,
                    "reconnect failed",
                    true,
                    connect_generation,
                ));
                state.status_message = "reconnecting...".into();
                state.dirty = true;
            }
        }

        if let Some(entry) = state.pending_connect_saved.take() {
            if connecting {
                state.status_message = "connect already in progress".into();
                state.dirty = true;
            } else {
                connecting = true;
                connect_generation = connect_generation.wrapping_add(1);
                let config = entry.to_config();
                let read_only = state.read_only;
                state.connecting = true;
                state.connect_started = Some(std::time::Instant::now());
                state.connect_label = format!("{} ({})", entry.name, entry.handle());
                connect_handle = Some(spawn_connect(
                    &connect_tx,
                    config,
                    read_only,
                    format!("connect failed: {}", entry.name),
                    false,
                    connect_generation,
                ));
                state.status_message = format!("connecting {}", entry.name);
                state.dirty = true;
            }
        }

        if let Some(url) = state.pending_connect.take() {
            if connecting {
                state.status_message = "connect already in progress".into();
                state.dirty = true;
            } else {
                match ConnectionConfig::from_target(&url, Some(&connection_config)) {
                    Ok(parsed) => {
                        connecting = true;
                        connect_generation = connect_generation.wrapping_add(1);
                        let read_only = state.read_only;
                        state.connecting = true;
                        state.connect_started = Some(std::time::Instant::now());
                        state.connect_label = parsed.masked();
                        connect_handle = Some(spawn_connect(
                            &connect_tx,
                            parsed,
                            read_only,
                            "connect failed",
                            false,
                            connect_generation,
                        ));
                        state.status_message = "connecting...".into();
                        state.dirty = true;
                    }
                    Err(error) => {
                        state.status_message = format!("connect failed: {}", error.message());
                        state.dirty = true;
                    }
                }
            }
        }

        if state.pending_tree_refresh {
            state.pending_tree_refresh = false;
            if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = EventSender {
                    session,
                    tx: tx.clone(),
                };
                tokio::spawn(async move {
                    match connection.list_schemas().await {
                        Ok(nodes) => {
                            let _ = sender.send(DbEvent::CatalogSchemas(nodes));
                            if let Ok(all) = connection.load_catalog().await {
                                let _ = sender.send(DbEvent::CatalogLoaded(all));
                            }
                            if let Ok(graph) = connection.load_schema_graph().await {
                                let _ = sender.send(DbEvent::SchemaGraph(Box::new(graph)));
                            }
                        }
                        Err(error) => {
                            let _ = sender.send(DbEvent::Error {
                                message: error.message(),
                                position: error.position(),
                                buffer_start: 0,
                                txn: connection.transaction_status(),
                            });
                        }
                    }
                });
            } else {
                state.status_message = "not connected".into();
                state.dirty = true;
            }
        }

        if state.pending_graph_refresh {
            state.pending_graph_refresh = false;
            if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = EventSender {
                    session,
                    tx: tx.clone(),
                };
                tokio::spawn(async move {
                    match connection.load_schema_graph().await {
                        Ok(graph) => {
                            let _ = sender.send(DbEvent::SchemaGraph(Box::new(graph)));
                        }
                        Err(error) => {
                            let _ = sender.send(DbEvent::Error {
                                message: error.message(),
                                position: error.position(),
                                buffer_start: 0,
                                txn: connection.transaction_status(),
                            });
                        }
                    }
                });
            } else {
                state.status_message = "not connected".into();
                state.dirty = true;
            }
        }

        if state.pending_catalog_refresh {
            state.pending_catalog_refresh = false;
            if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = EventSender {
                    session,
                    tx: tx.clone(),
                };
                tokio::spawn(async move {
                    if let Ok(all) = connection.load_catalog().await {
                        let _ = sender.send(DbEvent::CatalogLoaded(all));
                    }
                });
            } else {
                state.status_message = "not connected".into();
                state.dirty = true;
            }
        }

        if let Some(parent_id) = state.pending_tree_detail.take() {
            if let Some(node) = state.tree_nodes.get(&parent_id).cloned() {
                if let Some(connection) = db.as_ref() {
                    let connection = connection.clone();
                    let sender = EventSender {
                        session,
                        tx: tx.clone(),
                    };
                    tokio::spawn(async move {
                        match connection.detail(&node).await {
                            Ok(text) => {
                                let _ = sender.send(DbEvent::CatalogDetail {
                                    id: node.id.clone(),
                                    text,
                                });
                            }
                            Err(error) => {
                                let _ = sender.send(DbEvent::Error {
                                    message: error.message(),
                                    position: error.position(),
                                    buffer_start: 0,
                                    txn: connection.transaction_status(),
                                });
                            }
                        }
                    });
                } else {
                    state.status_message = "not connected".into();
                    state.dirty = true;
                }
            } else {
                state.status_message = "unknown node".into();
                state.dirty = true;
            }
        }

        if let Some(parent_id) = state.pending_tree_children.take() {
            if let Some(node) = state.tree_nodes.get(&parent_id).cloned() {
                if let Some(connection) = db.as_ref() {
                    let connection = connection.clone();
                    let sender = EventSender {
                        session,
                        tx: tx.clone(),
                    };
                    tokio::spawn(async move {
                        match connection.list_children(&node).await {
                            Ok(nodes) => {
                                let _ = sender.send(DbEvent::CatalogChildren {
                                    parent_id: node.id.clone(),
                                    nodes,
                                });
                            }
                            Err(error) => {
                                let _ = sender.send(DbEvent::Error {
                                    message: error.message(),
                                    position: error.position(),
                                    buffer_start: 0,
                                    txn: connection.transaction_status(),
                                });
                            }
                        }
                    });
                } else {
                    state.status_message = "not connected".into();
                    state.dirty = true;
                }
            } else {
                state.status_message = "unknown node".into();
                state.dirty = true;
            }
        }

        if let Some(export) = state.pending_export.take() {
            if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = EventSender {
                    session,
                    tx: tx.clone(),
                };
                tokio::spawn(async move {
                    let result = pgx_db::copy::copy_query_to_file(
                        &connection,
                        &export.sql,
                        std::path::Path::new(&export.path),
                        export.format,
                    )
                    .await;
                    let event = match result {
                        Ok(chunks) => DbEvent::ExportDone {
                            ok: true,
                            message: format!(
                                "exported full result to {} ({chunks} chunks)",
                                export.path
                            ),
                        },
                        Err(error) => DbEvent::ExportDone {
                            ok: false,
                            message: error.message(),
                        },
                    };
                    let _ = sender.send(event);
                });
            } else {
                state.status_message = "not connected".into();
                state.dirty = true;
            }
        }

        if state.pending_cancel_copy {
            state.pending_cancel_copy = false;
            if let Some(task) = copy_handle.take() {
                task.abort();
            }
            state.copy_running = false;
            state.status_message = "copy cancelled".into();
            state.toasts.show("copy cancelled", 10);
            state.dirty = true;
        }

        if let Some(request) = state.pending_copy.take() {
            if state.read_only && request.direction == action::CopyDirection::Import {
                state.status_message = r"read-only: \copy import rejected".into();
                state.toasts.show(r"read-only: \copy import rejected", 20);
                state.dirty = true;
            } else if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = EventSender {
                    session,
                    tx: tx.clone(),
                };
                state.copy_running = true;
                copy_handle = Some(tokio::spawn(async move {
                    let path = std::path::PathBuf::from(&request.path);
                    let result = match request.direction {
                        action::CopyDirection::Import => {
                            let columns: Vec<String> = request
                                .columns
                                .split(',')
                                .map(|column| column.trim().to_owned())
                                .filter(|column| !column.is_empty())
                                .collect();
                            pgx_db::copy::copy_from_file(
                                &connection,
                                &request.table,
                                &path,
                                request.format,
                                &columns,
                            )
                            .await
                            .map_err(|error| error.message())
                            .map(|count| format!("imported {count} bytes into {}", request.table))
                        }
                        action::CopyDirection::Export => {
                            let query = format!("SELECT * FROM {}", request.table);
                            match request.format {
                                pgx_db::export::Format::Csv | pgx_db::export::Format::Tsv => {
                                    pgx_db::copy::copy_query_to_file(
                                        &connection,
                                        &query,
                                        &path,
                                        request.format,
                                    )
                                    .await
                                    .map_err(|error| error.message())
                                    .map(|chunks| {
                                        format!(
                                            "exported {} to {} ({chunks} chunks)",
                                            request.table, request.path
                                        )
                                    })
                                }
                                format => connection
                                    .run(&query, 50_000)
                                    .await
                                    .map_err(|error| error.message())
                                    .and_then(|sets| {
                                        let set = sets.first().cloned().unwrap_or_else(|| {
                                            let mut set = ResultSet::new(
                                                query.clone(),
                                                std::time::Duration::ZERO,
                                            );
                                            set.columns = vec!["result".into()];
                                            set
                                        });
                                        std::fs::File::create(&path)
                                            .map_err(|error| error.to_string())
                                            .and_then(|mut file| {
                                                let table = request.table.clone();
                                                if format == pgx_db::export::Format::Sql {
                                                    pgx_db::export::write_inserts_as(
                                                        &mut file, &table, &set,
                                                    )
                                                    .map_err(|error| error.to_string())
                                                } else {
                                                    pgx_db::export::write_set(
                                                        &mut file, &set, format,
                                                    )
                                                    .map_err(|error| error.to_string())
                                                }
                                            })
                                            .map(|()| {
                                                format!(
                                                    "exported {} rows to {}",
                                                    set.rows.len(),
                                                    request.path
                                                )
                                            })
                                    }),
                            }
                        }
                    };
                    let event = match result {
                        Ok(message) => DbEvent::CopyDone { ok: true, message },
                        Err(message) => DbEvent::CopyDone { ok: false, message },
                    };
                    let _ = sender.send(event);
                }));
                state.dirty = true;
            } else {
                state.status_message = "not connected".into();
                state.dirty = true;
            }
        }

        if let Some(entry) = state.pending_conn_test.take() {
            let sender = EventSender {
                session,
                tx: tx.clone(),
            };
            tokio::spawn(async move {
                let name = entry.name.clone();
                let result = connect_task(entry.to_config(), true).await;
                let event = match result {
                    Ok(_) => DbEvent::ConnTestResult {
                        name,
                        ok: true,
                        message: format!("{} reachable · read-only probe closed", entry.handle()),
                    },
                    Err(error) => DbEvent::ConnTestResult {
                        name,
                        ok: false,
                        message: error,
                    },
                };
                let _ = sender.send(event);
            });
            state.dirty = true;
        }

        if let Some(request) = state.pending_schema_diff.take() {
            let resolve = |value: &str| -> Result<(ConnectionConfig, String), String> {
                if let Some(entry) = state.connections.get(value) {
                    Ok((entry.to_config(), entry.name.clone()))
                } else {
                    let config = ConnectionConfig::from_target(value, Some(&connection_config))
                        .map_err(|error| error.message())?;
                    let label = config.masked();
                    Ok((config, label))
                }
            };
            match (resolve(&request.left), resolve(&request.right)) {
                (Ok((left_config, left_label)), Ok((right_config, right_label))) => {
                    let sender = EventSender {
                        session,
                        tx: tx.clone(),
                    };
                    tokio::spawn(async move {
                        let event = match (
                            connect_task(left_config, true).await,
                            connect_task(right_config, true).await,
                        ) {
                            (Ok((left_conn, _)), Ok((right_conn, _))) => {
                                match (
                                    left_conn.load_schema_snapshot().await,
                                    right_conn.load_schema_snapshot().await,
                                ) {
                                    (Ok(left), Ok(right)) => {
                                        let text = pgx_db::schema_diff::diff(
                                            &left,
                                            &right,
                                            &left_label,
                                            &right_label,
                                        );
                                        DbEvent::SchemaDiff { ok: true, text }
                                    }
                                    (Err(error), _) | (_, Err(error)) => DbEvent::SchemaDiff {
                                        ok: false,
                                        text: error.message(),
                                    },
                                }
                            }
                            (Err(error), _) | (_, Err(error)) => DbEvent::SchemaDiff {
                                ok: false,
                                text: error,
                            },
                        };
                        let _ = sender.send(event);
                    });
                    state.status_message = "loading schema diff".into();
                }
                (Err(error), _) | (_, Err(error)) => {
                    state.status_message = format!("schema diff failed: {error}");
                    state.toasts.show(&state.status_message.clone(), 25);
                }
            }
            state.dirty = true;
        }

        if let Some(request) = state.pending_run.take() {
            if state.read_only && interpolated_sql_is_write(&request.sql, &state.vars) {
                state.status_message = "read-only: write rejected".into();
                state.running = false;
                state.dirty = true;
            } else if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = EventSender {
                    session,
                    tx: tx.clone(),
                };
                let config = connection_config.clone();
                let vars = state.vars.clone();
                let previous_sql = state.last_sql.clone();
                let cancel_flag = state.cancel_flag.clone();
                let editor_text = state.editor.buffer.text();
                let mut output_target = state.output_file.clone();
                tokio::spawn(async move {
                    let started = Instant::now();
                    let lines = meta::parse_with_vars(&request.sql, &vars.as_map());
                    let has_meta = lines.iter().any(|line| matches!(line, meta::Line::Meta(_)));
                    if !has_meta {
                        // Plain SQL path, but keep `:var` interpolation from
                        // the parsed lines (there is exactly one SQL run).
                        let text = match lines.as_slice() {
                            [meta::Line::Sql(sql)] => sql.clone(),
                            _ => request.sql.clone(),
                        };
                        match connection.run(&text, 50_000).await {
                            Ok(sets) => {
                                let elapsed = started.elapsed();
                                let txn = connection.transaction_status();
                                let mut write_error = None;
                                if let Some(path) = output_target.as_ref()
                                    && let Err(error) =
                                        append_sets_to_file(path, &sets, pset_export_format(&vars))
                                {
                                    write_error = Some(error);
                                }
                                let _ = sender.send(DbEvent::Results {
                                    sets,
                                    elapsed,
                                    txn,
                                    sql: Some(text),
                                });
                                if let Some(message) = write_error {
                                    let _ = sender.send(DbEvent::ExportDone { ok: false, message });
                                }
                            }
                            Err(error) => {
                                let position = error.position();
                                let message = error.message();
                                let lower = message.to_ascii_lowercase();
                                if lower.contains("closed") || lower.contains("connection") {
                                    let _ = sender.send(DbEvent::Disconnected);
                                } else {
                                    let _ = sender.send(DbEvent::Error {
                                        message,
                                        position,
                                        buffer_start: request.start,
                                        txn: connection.transaction_status(),
                                    });
                                }
                            }
                        }
                        return;
                    }
                    let mut vars = vars;
                    let mut last_sets: Vec<ResultSet> = Vec::new();
                    let mut last_error: Option<String> = None;
                    let mut last_sql = previous_sql;
                    let mut batch_sql: Option<String> = None;
                    let mut fresh_sql = false;
                    let mut cancelled = false;
                    for line in &lines {
                        let is_sql_line = matches!(line, meta::Line::Sql(_));
                        if let meta::Line::Sql(sql) = line {
                            last_sql = Some(sql.clone());
                            batch_sql = Some(sql.clone());
                        }
                        let previous_was_sql = fresh_sql;
                        let outcome = meta::commands::execute(
                            Some(&connection),
                            line,
                            Some(&config),
                            &mut vars,
                        )
                        .await;
                        match outcome {
                            meta::commands::Outcome::Quit => {
                                let _ = sender.send(DbEvent::Quit);
                                return;
                            }
                            meta::commands::Outcome::Connect(url) => {
                                let _ = sender.send(DbEvent::ReconnectRequest(url));
                                return;
                            }
                            meta::commands::Outcome::Rows(sets) => {
                                if let Some(path) = output_target.as_ref()
                                    && let Err(error) =
                                        append_sets_to_file(path, &sets, pset_export_format(&vars))
                                {
                                    last_error = Some(error);
                                }
                                last_sets = sets;
                            }
                            meta::commands::Outcome::Text(text) => {
                                if let Some(path) = output_target.as_ref()
                                    && let Err(error) = append_text_to_file(path, &text)
                                {
                                    last_error = Some(error);
                                }
                                last_sets = text_result(&text);
                            }
                            meta::commands::Outcome::Message(text) => {
                                last_sets = text_result(&text);
                            }
                            meta::commands::Outcome::Expanded(value) => {
                                let _ = sender.send(DbEvent::SetExpanded(value));
                            }
                            meta::commands::Outcome::Include(path) => {
                                run_included_script(
                                    Some(&connection),
                                    Some(&config),
                                    &mut vars,
                                    &sender,
                                    &path,
                                    &mut output_target,
                                    &mut last_sets,
                                    &mut last_error,
                                    0,
                                )
                                .await;
                            }
                            meta::commands::Outcome::Output(path) => {
                                // `\o file` truncates the target and redirects
                                // every following result/text output there;
                                // `\o` with no path restores normal output.
                                output_target = path.map(std::path::PathBuf::from);
                                if let Some(target) = output_target.as_ref()
                                    && let Err(error) = truncate_output(target)
                                {
                                    last_error = Some(error);
                                    output_target = None;
                                }
                                let label = match &output_target {
                                    Some(path) => format!("output → {}", path.display()),
                                    None => "output → stdout".to_owned(),
                                };
                                last_sets = text_result(&label);
                            }
                            meta::commands::Outcome::Watch(seconds) => {
                                if let Some(sql) = last_sql.clone() {
                                    let interval = u64::from(seconds) * 1000;
                                    loop {
                                        let tick_started = Instant::now();
                                        match connection.run(&sql, 50_000).await {
                                            Ok(sets) => {
                                                if let Some(path) = output_target.as_ref()
                                                    && let Err(error) = append_sets_to_file(
                                                        path,
                                                        &sets,
                                                        pset_export_format(&vars),
                                                    )
                                                {
                                                    last_error = Some(error);
                                                }
                                                last_sets = sets;
                                                batch_sql = Some(sql.clone());
                                                let elapsed = tick_started.elapsed();
                                                let txn = connection.transaction_status();
                                                let _ = sender.send(DbEvent::WatchUpdate {
                                                    sets: last_sets.clone(),
                                                    elapsed,
                                                    txn,
                                                });
                                            }
                                            Err(error) => {
                                                last_error = Some(error.message());
                                                break;
                                            }
                                        }
                                        let mut slept = 0u64;
                                        while slept < interval {
                                            if cancel_flag.load(Ordering::SeqCst) {
                                                break;
                                            }
                                            let step = 100.min(interval - slept);
                                            tokio::time::sleep(std::time::Duration::from_millis(
                                                step,
                                            ))
                                            .await;
                                            slept += step;
                                        }
                                        if cancel_flag.load(Ordering::SeqCst) {
                                            cancelled = true;
                                            break;
                                        }
                                    }
                                } else {
                                    last_error = Some("\\watch: no previous query".into());
                                }
                            }
                            meta::commands::Outcome::Run(expanded) => {
                                if expanded {
                                    let _ = sender.send(DbEvent::SetExpanded(Some(true)));
                                }
                                if previous_was_sql {
                                    // The SQL directly above already ran.
                                } else if let Some(sql) = last_sql.clone() {
                                    match connection.run(&sql, 50_000).await {
                                        Ok(sets) => {
                                            if let Some(path) = output_target.as_ref()
                                                && let Err(error) = append_sets_to_file(
                                                    path,
                                                    &sets,
                                                    pset_export_format(&vars),
                                                )
                                            {
                                                last_error = Some(error);
                                            }
                                            last_sets = sets;
                                            batch_sql = Some(sql);
                                        }
                                        Err(error) => last_error = Some(error.message()),
                                    }
                                } else {
                                    last_error = Some("\\g: no previous query".into());
                                }
                            }
                            meta::commands::Outcome::Edit => {
                                let _ = sender.send(DbEvent::EditRequest { text: editor_text });
                                return;
                            }
                            meta::commands::Outcome::Copy(args) => {
                                last_error = run_tui_copy(&connection, &args).await.err();
                            }
                            meta::commands::Outcome::Error(message) => last_error = Some(message),
                            meta::commands::Outcome::Silent => {}
                        }
                        fresh_sql = is_sql_line;
                    }
                    let elapsed = started.elapsed();
                    let txn = connection.transaction_status();
                    let _ = sender.send(DbEvent::BatchDone {
                        sets: last_sets,
                        elapsed,
                        txn,
                        vars: Box::new(vars),
                        error: last_error,
                        last_sql: batch_sql,
                        cancelled,
                        output_file: output_target,
                    });
                });
            } else {
                state.status_message = "not connected".into();
                state.running = false;
                state.dirty = true;
            }
        }
    }

    Ok(())
}

/// Convert plain text output into a single-column meta result set.
fn text_result(text: &str) -> Vec<ResultSet> {
    let mut set = ResultSet::new("meta".into(), std::time::Duration::from_secs(0));
    set.columns = vec!["meta".into()];
    for line in text.lines() {
        set.rows.push(vec![Some(line.to_owned())]);
    }
    vec![set]
}

/// Export format selected via `\pset format`, defaulting to CSV.
fn pset_export_format(vars: &meta::Vars) -> pgx_db::export::Format {
    pgx_db::export::Format::parse(vars.pset_format()).unwrap_or(pgx_db::export::Format::Csv)
}

fn truncate_output(path: &std::path::Path) -> Result<(), String> {
    std::fs::File::create(path)
        .map(|_| ())
        .map_err(|error| format!("cannot create {}: {error}", path.display()))
}

fn append_text_to_file(path: &std::path::Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    writeln!(file, "{text}").map_err(|error| format!("cannot write {}: {error}", path.display()))
}

/// Run `$VISUAL`/`$EDITOR` on `text` in a temp file; `Some` when changed.
fn external_editor_roundtrip(text: &str, path: &std::path::Path) -> Result<Option<String>, String> {
    let editor = env::var("VISUAL")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            env::var("EDITOR")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .ok_or_else(|| "$EDITOR is not set".to_owned())?;
    run_editor(text, path, &editor)
}

fn run_editor(text: &str, path: &std::path::Path, editor: &str) -> Result<Option<String>, String> {
    std::fs::write(path, text)
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    let outcome = (|| {
        let mut parts = editor.split_whitespace();
        let program = parts.next().ok_or_else(|| "$EDITOR is empty".to_owned())?;
        let status = std::process::Command::new(program)
            .args(parts)
            .arg(path)
            .status()
            .map_err(|error| format!("cannot run {program}: {error}"))?;
        if !status.success() {
            return Err(format!("editor exited with {status}"));
        }
        let edited = std::fs::read_to_string(path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        Ok((edited != text).then_some(edited))
    })();
    let _ = std::fs::remove_file(path);
    outcome
}

fn wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty())
}

/// Copy through `wl-copy` on Wayland; returns false when it is unavailable
/// or fails so the caller can fall back to arboard or OSC 52.
fn wl_copy(text: &str) -> bool {
    wl_copy_with("wl-copy", text)
}

fn wl_copy_with(program: &str, text: &str) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let Ok(mut child) = Command::new(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
    let succeeded = child.wait().is_ok_and(|status| status.success());
    wrote && succeeded
}

/// OSC 52 clipboard escape: works over SSH where no clipboard daemon runs.
///
/// Emits `CSI 52;c;<base64>;BEL` on stdout. Terminals that do not support
/// it ignore the sequence; those that do (kitty, wezterm, alacritty, foot,
/// GNOME Terminal, tmux passthrough) copy the text.
fn osc52_copy(text: &str) {
    use std::io::Write;
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        encoded.push(CHARS[(triple >> 18) as usize & 63] as char);
        encoded.push(CHARS[(triple >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            encoded.push(CHARS[(triple >> 6) as usize & 63] as char);
        } else {
            encoded.push('=');
        }
        if chunk.len() > 2 {
            encoded.push(CHARS[triple as usize & 63] as char);
        } else {
            encoded.push('=');
        }
    }
    let mut stdout = std::io::stdout();
    let _ = write!(stdout, "\x1b]52;c;{encoded}\x07");
    let _ = stdout.flush();
}

/// `\copy table from|to 'file'` in the TUI: client-side CSV streaming.
async fn run_tui_copy(
    connection: &pgx_db::exec::DbConnection,
    args: &[String],
) -> Result<String, String> {
    let (Some(table), Some(direction), Some(path)) = (args.first(), args.get(1), args.get(2))
    else {
        return Err("\\copy expects: \\copy table from|to 'file'".into());
    };
    let path = std::path::PathBuf::from(path.trim_matches('\''));
    let direction = direction.to_ascii_lowercase();
    let result = if direction == "from" {
        pgx_db::copy::copy_csv_from_file(connection, table, &path).await
    } else if direction == "to" {
        pgx_db::copy::copy_out_to_file(
            connection,
            &format!("COPY {table} TO STDOUT WITH (FORMAT csv, HEADER true)"),
            &path,
        )
        .await
    } else {
        return Err("\\copy direction must be from or to".into());
    };
    match result {
        Ok(count) => Ok(format!("{count} units copied to {}", path.display())),
        Err(error) => Err(error.message()),
    }
}

fn positional_url(args: &[String]) -> Option<&str> {
    args.iter()
        .map(String::as_str)
        .find(|arg| *arg != "--read-only")
}

/// Apply server-side read-only mode, or explicitly turn it back off.
async fn apply_server_read_only(connection: &DbConnection, read_only: bool) -> Result<(), String> {
    if read_only {
        connection
            .set_read_only()
            .await
            .map_err(|error| error.message())
    } else {
        connection
            .run("SET default_transaction_read_only = off", 1)
            .await
            .map(|_| ())
            .map_err(|error| error.message())
    }
}

/// Reject writes hidden behind `:var` interpolation or `\set` earlier in the
/// same buffer before the run task executes anything.
fn interpolated_sql_is_write(sql: &str, vars: &meta::Vars) -> bool {
    let mut vars = vars.clone();
    let mut batch = String::new();
    for raw in sql.split('\n') {
        let interpolated = meta::interpolate_line(raw, &vars.as_map());
        let trimmed = interpolated.trim_start();
        if trimmed.starts_with('\\') {
            if crate::guard::is_write(&batch) {
                return true;
            }
            batch.clear();
            if let Some(meta::Line::Meta(command)) = meta::parse(trimmed).into_iter().next() {
                match command.name.as_str() {
                    "set" => {
                        let _ = vars.set(&command.args);
                    }
                    "unset" => {
                        let _ = vars.unset(&command.args);
                    }
                    "copy"
                        if command
                            .args
                            .get(1)
                            .is_some_and(|direction| direction.eq_ignore_ascii_case("from")) =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
        } else {
            if !batch.is_empty() {
                batch.push('\n');
            }
            batch.push_str(&interpolated);
        }
    }
    crate::guard::is_write(&batch)
}

fn format_clock(secs: u64) -> String {
    let day = secs % 86_400;
    format!("{:02}:{:02}:{:02}", day / 3600, (day % 3600) / 60, day % 60)
}

fn tick_toasts(state: &mut AppState) {
    if state.toasts.tick() {
        state.dirty = true;
    }
}

/// Clamp a popup rectangle into `area`, returning `None` when it would be
/// zero-sized.
fn clamp_popup(area: Rect, x: u16, y: u16, width: u16, height: u16) -> Option<Rect> {
    let width = width.min(area.width);
    let height = height.min(area.height);
    if width == 0 || height == 0 {
        return None;
    }
    let max_x = area.x.saturating_add(area.width.saturating_sub(width));
    let max_y = area.y.saturating_add(area.height.saturating_sub(height));
    Some(Rect {
        x: x.clamp(area.x, max_x),
        y: y.clamp(area.y, max_y),
        width,
        height,
    })
}

fn draw(frame: &mut Frame<'_>, state: &AppState) {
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
        let window = rows.get(scroll..).unwrap_or(&[]);
        pgx_ui::help::render_tab(
            frame,
            frame.area(),
            window,
            state.help_tab,
            &state.help_filter,
            state.help_searching,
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
                    let plan_text = if set.columns.len() == 1 {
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
                    for message in messages.into_iter().take(limit.saturating_sub(1)) {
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

fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste,
            Show
        );
        default_hook(info);
    }));
}

fn termination_signals() -> [i32; 4] {
    [SIGTERM, SIGINT, SIGHUP, SIGQUIT]
}

fn install_signal_hook() -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut signals) = Signals::new(termination_signals()) {
        let hook = flag.clone();
        std::thread::spawn(move || {
            for _ in signals.forever() {
                hook.store(true, Ordering::SeqCst);
            }
        });
    }
    flag
}

#[cfg(test)]
mod tests {
    use super::{
        EventSender, clamp_popup, connect_task, interpolated_sql_is_write, positional_url,
        pset_export_format, run_editor, run_included_script, termination_signals, tick_toasts,
        wl_copy_with,
    };
    use crate::action::AppState;
    use pgx_db::{config::ConnectionConfig, export::Format, meta::Vars};
    use ratatui::layout::Rect;
    use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};

    #[test]
    fn wl_copy_pipes_text_and_reports_failure() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pgx-wl-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let output = dir.join("out.txt");
        let script = dir.join("wl-copy");
        std::fs::write(
            &script,
            format!("#!/bin/sh\ncat > '{}'\n", output.display()),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert!(wl_copy_with(script.to_str().unwrap(), "a\nb"));
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "a\nb");
        assert!(!wl_copy_with("pgx-no-such-wl-copy", "x"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn positional_url_skips_read_only_flag() {
        let args = vec!["--read-only".to_owned(), "postgres://h/db".to_owned()];
        assert_eq!(positional_url(&args), Some("postgres://h/db"));
        let args = vec!["postgres://h/db".to_owned(), "--read-only".to_owned()];
        assert_eq!(positional_url(&args), Some("postgres://h/db"));
        assert_eq!(positional_url(&["--read-only".to_owned()]), None);
    }

    #[test]
    fn termination_signals_cover_interrupt_hangup_quit_and_term() {
        let signals = termination_signals();
        for signal in [SIGTERM, SIGINT, SIGHUP, SIGQUIT] {
            assert!(signals.contains(&signal));
        }
    }

    #[test]
    fn interpolated_read_only_guard_catches_expanded_writes() {
        assert!(!interpolated_sql_is_write("select 1", &Vars::default()));
        assert!(interpolated_sql_is_write("delete from t", &Vars::default()));
        let mut vars = Vars::default();
        vars.set(&["payload".into(), "drop table t".into()])
            .unwrap();
        assert!(interpolated_sql_is_write("select 1; :payload", &vars));
        // Sequential \set hides a write only after interpolation.
        let text = "\\set stmt delete from users\n:stmt";
        assert!(interpolated_sql_is_write(text, &Vars::default()));
        assert!(interpolated_sql_is_write(
            "\\copy users from 'x.csv'",
            &Vars::default()
        ));
        assert!(!interpolated_sql_is_write(
            "\\copy users to 'x.csv'",
            &Vars::default()
        ));
    }

    #[test]
    fn popup_clamp_rejects_zero_size_and_stays_in_area() {
        let area = Rect::new(0, 0, 20, 7);
        assert_eq!(clamp_popup(area, 0, 0, 0, 3), None);
        assert_eq!(clamp_popup(area, 0, 0, 3, 0), None);
        let popup = clamp_popup(area, 100, 100, 30, 10).expect("clamped");
        assert!(popup.x + popup.width <= area.width);
        assert!(popup.y + popup.height <= area.height);
        assert_eq!((popup.x, popup.y, popup.width, popup.height), (0, 0, 20, 7));
    }

    #[test]
    fn toast_tick_marks_dirty_until_expired() {
        let mut state = AppState {
            dirty: false,
            ..AppState::default()
        };
        state.toasts.show("notify: job_done", 2);
        state.dirty = false;
        tick_toasts(&mut state);
        assert!(state.dirty);
        state.dirty = false;
        tick_toasts(&mut state);
        assert!(state.dirty);
        state.dirty = false;
        tick_toasts(&mut state);
        assert!(state.dirty);
        state.dirty = false;
        tick_toasts(&mut state);
        assert!(!state.dirty);
    }

    #[tokio::test]
    async fn connect_task_returns_human_readable_connection_error() {
        let config = ConnectionConfig::from_url("postgres://user@127.0.0.1:1/db?sslmode=disable")
            .expect("valid config");
        let error = match connect_task(config, false).await {
            Ok(_) => panic!("port 1 must refuse the connection"),
            Err(error) => error,
        };
        assert!(!error.is_empty());
        let lower = error.to_lowercase();
        assert!(
            lower.contains("refused") || lower.contains("connect"),
            "unhelpful connect error: {error}"
        );
        assert_ne!(error, "db error", "server details must not be hidden");
    }

    #[test]
    fn pset_format_selects_export_format() {
        let mut vars = Vars::default();
        assert_eq!(pset_export_format(&vars), Format::Csv);
        vars.set_pset("format", Some("tsv")).expect("pset format");
        assert_eq!(pset_export_format(&vars), Format::Tsv);
        vars.set_pset("format", Some("aligned"))
            .expect("aligned psql format");
        assert_eq!(pset_export_format(&vars), Format::Csv);
    }

    #[test]
    fn editor_roundtrip_reports_unchanged_and_failure() {
        let path = std::env::temp_dir().join(format!(
            "pgx-editor-test-{}-{:?}.sql",
            std::process::id(),
            std::thread::current().id()
        ));
        assert_eq!(run_editor("select 1;\n", &path, "true"), Ok(None));
        assert!(!path.exists());
        assert!(run_editor("select 1;\n", &path, "false").is_err());
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn nested_include_applies_output_redirection() {
        let dir = std::env::temp_dir().join(format!(
            "pgx-include-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("deep.out");
        let deeper = dir.join("deeper.sql");
        let inner = dir.join("inner.sql");
        let outer = dir.join("outer.sql");
        std::fs::write(&deeper, format!("\\o {}\n", target.display())).unwrap();
        std::fs::write(&inner, format!("\\i {}\n", deeper.display())).unwrap();
        std::fs::write(&outer, format!("\\i {}\n", inner.display())).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = EventSender { session: 1, tx };
        let mut vars = Vars::default();
        let mut output = None;
        let mut sets = Vec::new();
        let mut error = None;
        run_included_script(
            None,
            None,
            &mut vars,
            &sender,
            outer.to_str().unwrap(),
            &mut output,
            &mut sets,
            &mut error,
            0,
        )
        .await;
        assert!(error.is_none(), "{error:?}");
        assert_eq!(output.as_deref(), Some(target.as_path()));
        assert!(target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
