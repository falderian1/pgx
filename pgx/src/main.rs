mod action;
mod cli;
mod config;
mod event;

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
    meta,
    result::ResultSet,
};
use pgx_ui::{command, editor, layout::compute, results, status, theme::Theme, tree, which_key};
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
    if db.is_none() {
        state.status_message = "connection failed — :connect <url>".into();
    } else {
        state.pending_tree_refresh = true;
    }
    let theme = Theme::builtin(&config.theme);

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
    let mut clipboard = arboard::Clipboard::new().ok();

    while !terminated.load(Ordering::SeqCst) && !state.quit {
        while let Ok(event) = rx.try_recv() {
            state.reduce(Action::DbEvent(event));
        }

        if state.dirty {
            terminal.draw(|frame| draw(frame, &state, &theme))?;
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
                let rects = compute(area, &state.layout);
                let actions = event::from_event(event, &state, &rects, (size.width, size.height));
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
                if let Some(clip) = clipboard.as_mut() {
                    let _ = clip.set_text(clipboard_text);
                }
            }
        }

        if let Some(url) = state.pending_connect.take() {
            match ConnectionConfig::from_url(&url) {
                Ok(parsed) => {
                    connection_config = parsed;
                    match DbConnection::connect(&connection_config).await {
                        Ok(connection) => {
                            db = Some(connection);
                            let label = connection_config.masked();
                            state.reduce(Action::DbEvent(DbEvent::Connected(label)));
                        }
                        Err(error) => {
                            state.status_message = format!("connect failed: {error}");
                            state.dirty = true;
                        }
                    }
                }
                Err(error) => {
                    state.status_message = format!("invalid connection string: {error}");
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
                        }
                        Err(error) => {
                            let _ = sender.send(DbEvent::Error {
                                message: error.message(),
                                position: error.position(),
                                buffer_start: 0,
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

        if let Some(request) = state.pending_run.take() {
            if let Some(connection) = db.as_ref() {
                let connection = connection.clone();
                let sender = tx.clone();
                let config = connection_config.clone();
                let vars = state.vars.clone();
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
                                let _ = sender.send(DbEvent::Results { sets, elapsed, txn });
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
                                    });
                                }
                            }
                        }
                        return;
                    }
                    let mut vars = vars;
                    let mut last_sets: Vec<ResultSet> = Vec::new();
                    let mut last_error: Option<String> = None;
                    for line in &lines {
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
                            meta::commands::Outcome::Rows(sets) => last_sets = sets,
                            meta::commands::Outcome::Text(text) => {
                                let mut set = ResultSet::new(
                                    "meta".into(),
                                    std::time::Duration::from_secs(0),
                                );
                                set.columns = vec!["meta".into()];
                                for line in text.lines() {
                                    set.rows.push(vec![Some(line.to_owned())]);
                                }
                                last_sets = vec![set];
                            }
                            meta::commands::Outcome::Expanded(value) => {
                                let _ = sender.send(DbEvent::SetExpanded(value));
                            }
                            meta::commands::Outcome::Error(message) => last_error = Some(message),
                            meta::commands::Outcome::Silent => {}
                        }
                    }
                    let elapsed = started.elapsed();
                    let txn = connection.transaction_status();
                    let _ = sender.send(DbEvent::BatchDone {
                        sets: last_sets,
                        elapsed,
                        txn,
                        vars,
                        error: last_error,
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

fn draw(frame: &mut Frame<'_>, state: &AppState, theme: &Theme) {
    let rects = compute(frame.area(), &state.layout);

    editor::render(frame, rects.editor, &state.editor, theme, state.error_caret);
    results::render(frame, rects.results, &state.results, &state.grid, theme);
    if state.grid.inspecting
        && let Some(set) = state.results.first()
    {
        let popup = Rect {
            x: rects.results.x + 2,
            y: rects.results.y + 2,
            width: rects.results.width.saturating_sub(4).min(70),
            height: rects.results.height.saturating_sub(4).min(16),
        };
        results::render_inspector(frame, popup, set, &state.grid, theme);
    }

    tree::render(frame, rects.tree, &state.tree, theme);

    let mode = if state.mode == action::Mode::Command {
        state.mode.label()
    } else {
        state.editor.mode.label()
    };
    let details = [
        state.txn.as_str(),
        state.connection_label.as_str(),
        state.status_message.as_str(),
    ];
    status::render(
        frame,
        rects.status,
        state.focus.label(),
        mode,
        theme,
        &details,
    );
    command::render(
        frame,
        rects.command,
        state.mode == action::Mode::Command,
        &state.command,
        theme,
    );

    if !state.key_prefix.is_empty() || state.space_prefix {
        let height = 8.min(rects.editor.height);
        let popup = Rect {
            x: rects.editor.x + 1,
            y: rects.editor.y + rects.editor.height.saturating_sub(height + 1),
            width: 42.min(rects.editor.width.saturating_sub(2)),
            height,
        };
        if state.space_prefix {
            which_key::render_space(frame, popup, theme);
        } else {
            which_key::render(frame, popup, &state.key_prefix, &state.keymap, theme);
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
