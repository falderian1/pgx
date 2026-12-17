mod action;
mod cli;
mod config;
mod event;
mod guard;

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
use ratatui::{Frame, Terminal, backend::CrosstermBackend, layout::Rect};
use signal_hook::{consts::SIGTERM, iterator::Signals};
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
    let cli_read_only = args.iter().any(|arg| arg == "--read-only");
    let mut connection_config = match args.first() {
        Some(url) => ConnectionConfig::from_url(url)?,
        None => ConnectionConfig::from_env(),
    };
    let label = connection_config.masked();

    let (tx, mut rx) = mpsc::unbounded_channel::<DbEvent>();
    let mut db = match DbConnection::connect(&connection_config).await {
        Ok(connection) => {
            let _ = tx.send(DbEvent::Connected(label.clone()));
            Some(connection)
        }
        Err(error) => {
            eprintln!("connect failed: {error}");
            None
        }
    };

    let mut state = AppState::default();
    state.layout.tree_width = config.tree_width;
    state.layout.editor_height = config.editor_height;
    state.confirm_dangerous = config.confirm_dangerous;
    // History and snippets load off the event loop before the UI starts;
    // both are small files and failures degrade to empty state.
    if let Some(path) = state.history_path.clone() {
        state.history = pgx_db::history::History::load(&path);
    }
    if let Some(path) = pgx_db::snippets::Snippets::default_path() {
        state.snippets = pgx_db::snippets::Snippets::load(&path);
    }
    if let Some(path) = state.connections_path.clone() {
        state.connections = pgx_db::connections::Connections::load(&path);
    }
    // --read-only: server-side enforcement on the main connection.
    if cli_read_only
        && let Some(connection) = db.as_ref()
        && connection.set_read_only().await.is_ok()
    {
        state.read_only = true;
        state.status_message = "read-only".into();
    }
    // NOTIFY listener state: receiver + task, started on :listen. The task
    // is aborted when a new :listen replaces it.
    let mut notify_rx: Option<tokio::sync::mpsc::UnboundedReceiver<pgx_db::notify::Notification>> =
        None;
    let mut notify_task: Option<tokio::task::JoinHandle<()>> = None;
    if db.is_none() {
        state.status_message = "connection failed — :connect <url>".into();
    } else {
        state.pending_tree_refresh = true;
    }
    let theme = Theme::builtin(&config.theme);
    state.theme = theme.clone();
    state.theme_name = config.theme.clone();

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )?;
    let backend = TerminalBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    let _guard = TerminalGuard;
    if let Ok(size) = terminal.size() {
        state.term_size = (size.width, size.height);
    }
    let mut clipboard = arboard::Clipboard::new().ok();

    while !terminated.load(Ordering::SeqCst) && !state.quit {
        while let Ok(event) = rx.try_recv() {
            state.reduce(Action::DbEvent(event));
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

        if state.dirty {
            terminal.draw(|frame| draw(frame, &state))?;
            state.dirty = false;
        }

        if ct_event::poll(Duration::from_millis(200))? {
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
                        if matches!(mouse.kind, ct_event::MouseEventKind::Down(_)) =>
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
                        match DbConnection::connect(&connection_config).await {
                            Ok(connection) => {
                                db = Some(connection);
                                let _ = tx.send(DbEvent::Connected(label.clone()));
                            }
                            Err(error) => {
                                state.status_message = format!("reconnect failed: {error}");
                                state.dirty = true;
                            }
                        }
                        continue;
                    }
                    state.reduce(action);
                }
                let clipboard_text = state
                    .pending_clipboard
                    .take()
                    .unwrap_or_else(|| state.editor.register.get().to_owned());
                if !clipboard_text.is_empty() {
                    // arboard for the local session; OSC 52 escape for SSH
                    // sessions where no clipboard server exists.
                    let copied = clipboard
                        .as_mut()
                        .map(|clip| clip.set_text(clipboard_text.clone()).is_ok())
                        .unwrap_or(false);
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
            match pgx_db::notify::start(&connection_config, &channels).await {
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

        if state.toasts.tick() {
            state.dirty = true;
        }

        if let Some(entry) = state.pending_connect_saved.take() {
            let config = entry.to_config();
            let label = config.masked();
            match DbConnection::connect(&config).await {
                Ok(connection) => {
                    db = Some(connection);
                    connection_config = config;
                    state.reduce(Action::DbEvent(DbEvent::Connected(label)));
                }
                Err(error) => {
                    state.status_message = format!("connect failed: {}: {error}", entry.name);
                    state.dirty = true;
                }
            }
        }

        if let Some(url) = state.pending_connect.take() {
            match ConnectionConfig::from_target(&url, Some(&connection_config)) {
                Ok(parsed) => match DbConnection::connect(&parsed).await {
                    Ok(connection) => {
                        connection_config = parsed;
                        db = Some(connection);
                        let label = connection_config.masked();
                        state.reduce(Action::DbEvent(DbEvent::Connected(label)));
                    }
                    Err(error) => {
                        state.status_message = format!("connect failed: {error}");
                        state.dirty = true;
                    }
                },
                Err(error) => {
                    state.status_message = format!("connect failed: {error}");
                    state.dirty = true;
                }
            }
        }

        if state.pending_tree_refresh {
            state.pending_tree_refresh = false;
            if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = tx.clone();
                tokio::spawn(async move {
                    match connection.list_schemas().await {
                        Ok(nodes) => {
                            let _ = sender.send(DbEvent::CatalogSchemas(nodes));
                            if let Ok(all) = connection.load_catalog().await {
                                let _ = sender.send(DbEvent::CatalogLoaded(all));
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

        if let Some(parent_id) = state.pending_tree_detail.take() {
            if let Some(node) = state.tree_nodes.get(&parent_id).cloned() {
                if let Some(connection) = db.as_ref() {
                    let connection = connection.clone();
                    let sender = tx.clone();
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
                    let sender = tx.clone();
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
                let sender = tx.clone();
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

        if let Some(request) = state.pending_run.take() {
            if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = tx.clone();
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
                                match std::fs::read_to_string(&path) {
                                    Ok(text) => {
                                        for line in meta::parse_with_vars(&text, &vars.as_map()) {
                                            let outcome = meta::commands::execute(
                                                Some(&connection),
                                                &line,
                                                Some(&config),
                                                &mut vars,
                                            )
                                            .await;
                                            match outcome {
                                                meta::commands::Outcome::Rows(sets) => {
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
                                                }
                                                meta::commands::Outcome::Text(text) => {
                                                    if let Some(path) = output_target.as_ref()
                                                        && let Err(error) =
                                                            append_text_to_file(path, &text)
                                                    {
                                                        last_error = Some(error);
                                                    }
                                                    last_sets = text_result(&text);
                                                }
                                                meta::commands::Outcome::Message(text) => {
                                                    last_sets = text_result(&text);
                                                }
                                                meta::commands::Outcome::Expanded(value) => {
                                                    let _ =
                                                        sender.send(DbEvent::SetExpanded(value));
                                                }
                                                meta::commands::Outcome::Error(message) => {
                                                    last_error = Some(message)
                                                }
                                                _ => {}
                                            }
                                        }
                                    }
                                    Err(error) => {
                                        last_error = Some(format!("cannot read {path}: {error}"));
                                    }
                                }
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

fn draw(frame: &mut Frame<'_>, state: &AppState) {
    let theme = &state.theme;
    let rects = compute(frame.area(), &state.layout);

    if state.help_open {
        let rows = pgx_ui::help::rows(&state.keymap);
        pgx_ui::help::render(frame, frame.area(), &rows, theme);
        return;
    }

    if state.pager.open {
        pgx_ui::pager::render(frame, frame.area(), &state.pager, theme);
        return;
    }

    // EXPLAIN viewer: when the current result is a single-column detail
    // set whose header mentions a plan, render the plan tree instead.
    if state.grid.inspecting
        && let Some(set) = state.active_set()
        && set.columns.len() == 1
    {
        let text: String = set
            .rows
            .iter()
            .filter_map(|row| row.first().and_then(|cell| cell.clone()))
            .collect::<Vec<_>>()
            .join("\n");
        if text.contains("cost=") {
            let lines = pgx_ui::explain::build(&text);
            let slow = pgx_ui::explain::slowest(&lines);
            pgx_ui::explain::render(frame, frame.area(), &lines, slow, theme);
            return;
        }
    }

    pgx_ui::pages::render_tabs(frame, rects.tabs, state.page, theme);

    match state.page {
        pgx_ui::pages::Page::Sql => {
            pgx_ui::tabs::render_bar(
                frame,
                rects.editor_tabs,
                &state.tabs,
                "▶ Alt-Enter run",
                theme,
            );
            editor::render(
                frame,
                rects.editor,
                &state.editor,
                theme,
                state.error_caret,
                state.focus == Pane::Editor,
            );
            let meta = match state.results.first() {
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
                {
                    let popup = Rect {
                        x: rects.results.x + 2,
                        y: rects.results.y + 2,
                        width: rects.results.width.saturating_sub(4).min(70),
                        height: rects.results.height.saturating_sub(4).min(16),
                    };
                    results::render_inspector(frame, popup, set, &state.grid, theme);
                }
            } else {
                let lines: Vec<ratatui::text::Line<'static>> = [
                    format!("status:      {}", state.status_message),
                    format!("transaction: {}", state.txn),
                    format!("connection:  {}", state.connection_label),
                    format!(
                        "read-only:   {}",
                        if state.read_only { "yes" } else { "no" }
                    ),
                ]
                .iter()
                .map(|line| {
                    ratatui::text::Line::from(ratatui::text::Span::styled(
                        line.clone(),
                        ratatui::style::Style::new().fg(theme.muted()),
                    ))
                })
                .collect();
                frame.render_widget(ratatui::widgets::Paragraph::new(lines), rects.results);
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
            pgx_ui::pages::render_history_sidebar(
                frame,
                rects.tree,
                &entries,
                state.history_selected,
                &state.history_query,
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
                    focused: state.focus == Pane::Tree,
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
            pgx_ui::pages::render_settings_sidebar(
                frame,
                rects.tree,
                state.settings_selected,
                state.focus == Pane::Tree,
                theme,
            );
            pgx_ui::pages::render_settings(
                frame,
                rects.main,
                pgx_ui::pages::SettingsView {
                    theme_name: &state.theme_name,
                    tree_width: state.layout.tree_width,
                    editor_height: state.layout.editor_height,
                    read_only: state.read_only,
                    confirm_dangerous: state.confirm_dangerous,
                    selected: state.settings_selected,
                },
                state.focus != Pane::Tree,
                theme,
            );
        }
    }

    let mode = if state.mode == action::Mode::Command {
        state.mode.label()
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
        pgx_ui::pages::Page::Settings => {
            if state.focus == Pane::Tree {
                "sidebar".into()
            } else {
                "settings".into()
            }
        }
    };
    let conn_short: String = state.connection_label.chars().take(36).collect();
    let mut details: Vec<&str> = vec![state.txn.as_str()];
    if state.read_only {
        details.push("read-only");
    }
    details.push(conn_short.as_str());
    details.push(state.status_message.as_str());
    let right: String = match state.page {
        pgx_ui::pages::Page::Sql => {
            let head = state.editor.selection.head();
            format!(
                "Ln {}, Col {} · SQL",
                state.editor.buffer.line_of(head) + 1,
                state.editor.buffer.column(head) + 1
            )
        }
        pgx_ui::pages::Page::History => "Enter opens in SQL".into(),
        pgx_ui::pages::Page::Connections => "Enter connect · n new · e edit · d delete".into(),
        pgx_ui::pages::Page::Settings => "theme · widths · safety".into(),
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
    command::render(
        frame,
        rects.command,
        state.mode == action::Mode::Command,
        &state.command,
        theme,
    );

    if !state.key_prefix.is_empty() || state.space_prefix {
        let area = frame.area();
        let height = 16.min(area.height.saturating_sub(2));
        let width = 42.min(area.width.saturating_sub(2));
        let popup = Rect {
            x: area.x + area.width.saturating_sub(width + 1),
            // Keep the status and command lines visible below the menu.
            y: area.y + area.height.saturating_sub(height + 2),
            width,
            height,
        };
        if state.space_prefix {
            which_key::render_space(frame, popup, theme);
        } else {
            which_key::render(frame, popup, &state.key_prefix, &state.keymap, theme);
        }
    }

    if state.page == pgx_ui::pages::Page::Sql
        && state.completion.open
        && !state.completion.candidates.is_empty()
    {
        let height = state.completion.candidates.len().min(12).saturating_add(2) as u16;
        let height = height.min(rects.editor.height);
        let width = 40.min(rects.editor.width.saturating_sub(2));
        let popup = Rect {
            x: rects.editor.x + rects.editor.width.saturating_sub(width),
            y: rects.editor.y + rects.editor.height.saturating_sub(height + 1),
            width,
            height,
        };
        pgx_ui::completion::render(frame, popup, &state.completion, theme);
    }

    if state.page == pgx_ui::pages::Page::Sql && state.picker.open {
        let height = 12.min(rects.editor.height);
        let width = 60.min(rects.editor.width.saturating_sub(2));
        let popup = Rect {
            x: rects.editor.x + rects.editor.width.saturating_sub(width),
            y: rects.editor.y + rects.editor.height.saturating_sub(height + 1),
            width,
            height,
        };
        pgx_ui::picker::render(frame, popup, &state.picker, theme);
    }

    if state.page == pgx_ui::pages::Page::Sql && state.editor_searching {
        let area = frame.area();
        let width = 60.min(area.width.saturating_sub(2));
        let popup = Rect {
            x: area.x + area.width.saturating_sub(width + 1),
            y: area.y + 1,
            width,
            height: 3,
        };
        pgx_ui::editor::render_search_prompt(frame, popup, &state.editor_search, theme);
    }

    pgx_ui::context_menu::render(frame, frame.area(), &state.context, theme);

    pgx_ui::toast::render(frame, frame.area(), &state.toasts, theme);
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

fn install_signal_hook() -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut signals) = Signals::new([SIGTERM]) {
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
    use super::{pset_export_format, run_editor};
    use pgx_db::{export::Format, meta::Vars};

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
}
