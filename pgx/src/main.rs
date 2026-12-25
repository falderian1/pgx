mod action;
mod cli;
mod config;
mod draw;
mod event;
mod guard;
#[cfg(test)]
mod main_tests;
mod ops;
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
use draw::draw;
use ops::{
    append_redirected_sets, append_text_to_file, apply_server_read_only, clamp_popup,
    external_editor_roundtrip, format_clock, interpolated_sql_is_write, osc52_copy, positional_url,
    run_tui_copy, text_result, tick_toasts, truncate_output, wayland_session, wl_copy,
};
use pgx_db::{
    config::ConnectionConfig,
    exec::{CURSOR_CHUNK_ROWS, DbConnection, DbEvent},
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
                        && let Err(error) = append_redirected_sets(target, &sets, vars)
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
            compact: config.compact,
            tree_hidden: config.tree_hidden,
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
            if !session_matches(session, event_session) {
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
                        let run_result = connection
                            .run_streaming(&text, 50_000, CURSOR_CHUNK_ROWS, |chunk| {
                                let _ = sender.send(DbEvent::ResultChunk(chunk));
                            })
                            .await;
                        match run_result {
                            Ok(sets) => {
                                let elapsed = started.elapsed();
                                let txn = connection.transaction_status();
                                let mut write_error = None;
                                if let Some(path) = output_target.as_ref()
                                    && let Err(error) = append_redirected_sets(path, &sets, &vars)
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
                                    && let Err(error) = append_redirected_sets(path, &sets, &vars)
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
                                                    && let Err(error) =
                                                        append_redirected_sets(path, &sets, &vars)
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
                                                && let Err(error) =
                                                    append_redirected_sets(path, &sets, &vars)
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

fn session_matches(current: u64, event_session: u64) -> bool {
    current == event_session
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
