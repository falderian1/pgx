//! Background database work and results sent back to the UI thread.

use eframe::egui;
use pgx_db::{
    catalog::CatalogNode,
    config::ConnectionConfig,
    copy,
    error::DbError,
    exec::DbConnection,
    export::{self, Format},
    meta::{self, Line, Vars},
    notify,
    result::ResultSet,
    schema_graph::SchemaGraph,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::{runtime::Runtime, sync::mpsc::UnboundedSender, task::JoinHandle};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const ROW_CAP: usize = 50_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpandedChange {
    None,
    Toggle,
    Set(bool),
}

#[derive(Debug)]
pub struct QueryError {
    pub message: String,
    pub connection_lost: bool,
}

#[derive(Debug)]
pub struct QueryOutcome {
    pub sets: Vec<ResultSet>,
    pub error: Option<String>,
    pub connection_lost: bool,
    pub watch_seconds: Option<u32>,
    pub connect_request: Option<String>,
    pub expanded: ExpandedChange,
}

pub enum GuiEvent {
    Connected {
        result: Result<DbConnection, String>,
        config: ConnectionConfig,
    },
    ConnTest {
        name: String,
        ok: bool,
        message: String,
    },
    Schemas {
        result: Result<Vec<CatalogNode>, String>,
    },
    Catalog {
        result: Result<Vec<CatalogNode>, String>,
    },
    Graph {
        result: Result<SchemaGraph, String>,
    },
    Children {
        parent: String,
        result: Result<Vec<CatalogNode>, String>,
    },
    Detail {
        id: String,
        result: Result<String, String>,
    },
    Notification {
        channel: String,
        payload: String,
    },
    CopyDone {
        ok: bool,
        message: String,
    },
    Query {
        result: Result<QueryOutcome, QueryError>,
        elapsed_ms: u128,
        txn: String,
        sql: String,
        vars: Vars,
    },
    SchemaDiff {
        result: Result<String, String>,
    },
}

pub fn spawn_connect(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    config: ConnectionConfig,
    read_only: bool,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = match tokio::time::timeout(CONNECT_TIMEOUT, DbConnection::connect(&config))
            .await
        {
            Ok(Ok(connection)) => {
                if read_only {
                    match tokio::time::timeout(Duration::from_secs(4), connection.set_read_only())
                        .await
                    {
                        Ok(Ok(())) => Ok(connection),
                        Ok(Err(error)) => {
                            Err(format!("read-only setup failed: {}", error.message()))
                        }
                        Err(_) => Err("read-only setup timed out".into()),
                    }
                } else {
                    Ok(connection)
                }
            }
            Ok(Err(error)) => Err(error.message()),
            Err(_) => Err(format!(
                "connection timed out after {}s",
                CONNECT_TIMEOUT.as_secs()
            )),
        };
        let _ = tx.send(GuiEvent::Connected { result, config });
        ctx.request_repaint();
    });
}

pub fn spawn_schemas(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = connection
            .list_schemas()
            .await
            .map_err(|error| error.message());
        let _ = tx.send(GuiEvent::Schemas { result });
        ctx.request_repaint();
    });
}

pub fn spawn_catalog(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = connection
            .load_catalog()
            .await
            .map_err(|error| error.message());
        let _ = tx.send(GuiEvent::Catalog { result });
        ctx.request_repaint();
    });
}

pub fn spawn_graph(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = connection
            .load_schema_graph()
            .await
            .map_err(|error| error.message());
        let _ = tx.send(GuiEvent::Graph { result });
        ctx.request_repaint();
    });
}

pub fn spawn_schema_diff(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    left: ConnectionConfig,
    right: ConnectionConfig,
    left_label: String,
    right_label: String,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = async {
            let left_conn = tokio::time::timeout(CONNECT_TIMEOUT, DbConnection::connect(&left))
                .await
                .map_err(|_| format!("{left_label}: connect timed out"))?
                .map_err(|error| format!("{left_label}: {}", error.message()))?;
            let right_conn = tokio::time::timeout(CONNECT_TIMEOUT, DbConnection::connect(&right))
                .await
                .map_err(|_| format!("{right_label}: connect timed out"))?
                .map_err(|error| format!("{right_label}: {}", error.message()))?;
            let left_snapshot = left_conn
                .load_schema_snapshot()
                .await
                .map_err(|error| format!("{left_label}: {}", error.message()))?;
            let right_snapshot = right_conn
                .load_schema_snapshot()
                .await
                .map_err(|error| format!("{right_label}: {}", error.message()))?;
            Ok(pgx_db::schema_diff::diff(
                &left_snapshot,
                &right_snapshot,
                &left_label,
                &right_label,
            ))
        }
        .await;
        let _ = tx.send(GuiEvent::SchemaDiff { result });
        ctx.request_repaint();
    });
}

pub fn spawn_conn_test(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    name: String,
    config: ConnectionConfig,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = tokio::time::timeout(CONNECT_TIMEOUT, DbConnection::connect(&config)).await;
        let (ok, message) = match result {
            Ok(Ok(conn)) => {
                match tokio::time::timeout(Duration::from_secs(3), conn.run("SELECT 1", 1)).await {
                    Ok(Ok(_)) => (true, "reachable · SELECT 1 probe ok".to_owned()),
                    Ok(Err(error)) => (false, error.message()),
                    Err(_) => (false, "probe query timed out".to_owned()),
                }
            }
            Ok(Err(error)) => (false, error.message()),
            Err(_) => (
                false,
                format!("timed out after {}s", CONNECT_TIMEOUT.as_secs()),
            ),
        };
        let _ = tx.send(GuiEvent::ConnTest { name, ok, message });
        ctx.request_repaint();
    });
}

/// Aborts a child task when the forwarding task is dropped or aborted.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn spawn_notify(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    config: ConnectionConfig,
    channels: Vec<String>,
) -> JoinHandle<()> {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let started = notify::start(&config, &channels);
        match started {
            Ok((mut rx, task)) => {
                // Abort the LISTEN task when this forwarding task goes away.
                let _listener = AbortOnDrop(task);
                while let Some(item) = rx.recv().await {
                    let _ = tx.send(GuiEvent::Notification {
                        channel: item.channel,
                        payload: item.payload,
                    });
                    ctx.request_repaint();
                }
            }
            Err(error) => {
                let _ = tx.send(GuiEvent::Notification {
                    channel: "listen error".into(),
                    payload: error.message(),
                });
                ctx.request_repaint();
            }
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_copy_import(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
    table: String,
    path: String,
    format: Format,
    columns: Vec<String>,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = copy::copy_from_file(
            &connection,
            &table,
            std::path::Path::new(&path),
            format,
            &columns,
        )
        .await;
        let event = match result {
            Ok(count) => GuiEvent::CopyDone {
                ok: true,
                message: format!("imported {count} bytes into {table}"),
            },
            Err(error) => GuiEvent::CopyDone {
                ok: false,
                message: error.message(),
            },
        };
        let _ = tx.send(event);
        ctx.request_repaint();
    });
}

pub fn spawn_copy(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
    sql: String,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let result = run_copy(&connection, &sql).await;
        let event = match result {
            Ok(message) => GuiEvent::CopyDone { ok: true, message },
            Err(message) => GuiEvent::CopyDone { ok: false, message },
        };
        let _ = tx.send(event);
        ctx.request_repaint();
    });
}

async fn run_copy(connection: &DbConnection, sql: &str) -> Result<String, String> {
    let trimmed = sql.trim().trim_start_matches('\\');
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words
        .first()
        .is_none_or(|word| !word.eq_ignore_ascii_case("copy"))
    {
        return Err("expected \\copy table from|to 'file'".into());
    }
    let (Some(table), Some(direction), Some(path)) = (words.get(1), words.get(2), words.get(3))
    else {
        return Err("\\copy expects: \\copy table from|to 'file'".into());
    };
    let path = PathBuf::from(path.trim_matches('\''));
    let direction = direction.to_ascii_lowercase();
    let result = if direction == "from" {
        copy::copy_csv_from_file(connection, table, &path).await
    } else if direction == "to" {
        copy::copy_out_to_file(
            connection,
            &format!("COPY {table} TO STDOUT WITH (FORMAT csv, HEADER true)"),
            &path,
        )
        .await
    } else {
        return Err("\\copy direction must be from or to".into());
    };
    result
        .map(|count| format!("{count} units copied to {}", path.display()))
        .map_err(|error| error.message())
}

pub fn spawn_children(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
    parent: CatalogNode,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let id = parent.id.clone();
        let result = connection
            .list_children(&parent)
            .await
            .map_err(|error| error.message());
        let _ = tx.send(GuiEvent::Children { parent: id, result });
        ctx.request_repaint();
    });
}

pub fn spawn_detail(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
    node: CatalogNode,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let id = node.id.clone();
        let result = connection
            .detail(&node)
            .await
            .map_err(|error| error.message());
        let _ = tx.send(GuiEvent::Detail { id, result });
        ctx.request_repaint();
    });
}

pub fn spawn_query(
    runtime: &Runtime,
    ctx: &egui::Context,
    tx: UnboundedSender<GuiEvent>,
    connection: DbConnection,
    config: ConnectionConfig,
    sql: String,
    vars: Vars,
) {
    let ctx = ctx.clone();
    runtime.spawn(async move {
        let started = Instant::now();
        let result = run_query(&connection, &config, &sql, &vars).await;
        let txn = connection.transaction_status();
        let _ = tx.send(GuiEvent::Query {
            result,
            elapsed_ms: started.elapsed().as_millis(),
            txn,
            sql,
            vars,
        });
        ctx.request_repaint();
    });
}

struct ShellState<'a> {
    connection: &'a DbConnection,
    config: &'a ConnectionConfig,
    vars: &'a mut Vars,
    sets: &'a mut Vec<ResultSet>,
    error: &'a mut Option<String>,
    connection_lost: &'a mut bool,
    last_sql: &'a mut Option<String>,
    watch_seconds: &'a mut Option<u32>,
    connect_request: &'a mut Option<String>,
    output_file: &'a mut Option<PathBuf>,
    expanded: &'a mut ExpandedChange,
}

fn query_error(error: DbError) -> QueryError {
    let lost = error.is_connection_lost();
    QueryError {
        message: error.message(),
        connection_lost: lost,
    }
}

async fn run_query(
    connection: &DbConnection,
    config: &ConnectionConfig,
    sql: &str,
    vars: &Vars,
) -> Result<QueryOutcome, QueryError> {
    let lines = meta::parse_with_vars(sql, &vars.as_map());
    let has_meta = lines.iter().any(|line| matches!(line, Line::Meta(_)));
    if !has_meta {
        let text = match lines.as_slice() {
            [Line::Sql(sql)] => sql.clone(),
            _ => sql.to_owned(),
        };
        let sets = connection.run(&text, ROW_CAP).await.map_err(query_error)?;
        return Ok(QueryOutcome {
            sets,
            error: None,
            connection_lost: false,
            watch_seconds: None,
            connect_request: None,
            expanded: ExpandedChange::None,
        });
    }
    let mut vars = vars.clone();
    let mut sets = Vec::new();
    let mut error = None;
    let mut connection_lost = false;
    let mut last_sql: Option<String> = None;
    let mut watch_seconds = None;
    let mut connect_request = None;
    let mut output_file: Option<PathBuf> = None;
    let mut expanded = ExpandedChange::None;
    {
        let mut state = ShellState {
            connection,
            config,
            vars: &mut vars,
            sets: &mut sets,
            error: &mut error,
            connection_lost: &mut connection_lost,
            last_sql: &mut last_sql,
            watch_seconds: &mut watch_seconds,
            connect_request: &mut connect_request,
            output_file: &mut output_file,
            expanded: &mut expanded,
        };
        run_lines(&mut state, &lines).await;
    }
    Ok(QueryOutcome {
        sets,
        error,
        connection_lost,
        watch_seconds,
        connect_request,
        expanded,
    })
}

fn run_lines<'a>(
    state: &'a mut ShellState<'_>,
    lines: &'a [Line],
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        for line in lines {
            if let Line::Sql(sql) = line {
                *state.last_sql = Some(sql.clone());
                run_sql(state, sql).await;
                continue;
            }
            let outcome = meta::commands::execute(
                Some(state.connection),
                line,
                Some(state.config),
                &mut *state.vars,
            )
            .await;
            match outcome {
                meta::commands::Outcome::Rows(sets) => {
                    write_sets(state, &sets);
                    state.sets.extend(sets);
                }
                meta::commands::Outcome::Text(text) | meta::commands::Outcome::Message(text) => {
                    if let Some(path) = state.output_file.as_ref()
                        && let Err(error) = append_text(path, &text)
                    {
                        *state.error = Some(error);
                    }
                    state.sets.extend(text_sets(&text));
                }
                meta::commands::Outcome::Error(message) => *state.error = Some(message),
                meta::commands::Outcome::Expanded(value) => {
                    *state.expanded = match value {
                        None => ExpandedChange::Toggle,
                        Some(value) => ExpandedChange::Set(value),
                    };
                }
                meta::commands::Outcome::Silent => {}
                meta::commands::Outcome::Quit => {
                    state
                        .sets
                        .extend(text_sets("\\q is managed by the GUI window"));
                }
                meta::commands::Outcome::Run(expanded) => {
                    if expanded {
                        *state.expanded = ExpandedChange::Set(true);
                    }
                    if let Some(sql) = state.last_sql.clone() {
                        run_sql(state, &sql).await;
                    } else {
                        *state.error = Some("\\g: no previous query".into());
                    }
                }
                meta::commands::Outcome::Connect(url) => {
                    *state.connect_request = Some(url);
                }
                meta::commands::Outcome::Include(path) => match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        let included = meta::parse_with_vars(&text, &state.vars.as_map());
                        run_lines(state, &included).await;
                    }
                    Err(error) => {
                        *state.error = Some(format!("cannot read {path}: {error}"));
                    }
                },
                meta::commands::Outcome::Output(path) => {
                    *state.output_file = path.map(PathBuf::from);
                    state.sets.extend(text_sets(if state.output_file.is_some() {
                        "output redirected to file"
                    } else {
                        "output redirected to results"
                    }));
                }
                meta::commands::Outcome::Watch(seconds) => {
                    *state.watch_seconds = Some(seconds);
                    if let Some(sql) = state.last_sql.clone() {
                        run_sql(state, &sql).await;
                    } else {
                        *state.error = Some("\\watch: no previous query".into());
                    }
                }
                meta::commands::Outcome::Edit => {
                    *state.error = Some("\\e is only available from the primary editor".into());
                }
                meta::commands::Outcome::Copy(args) => {
                    let sql = format!("copy {}", args.join(" "));
                    match run_copy(state.connection, &sql).await {
                        Ok(message) => state.sets.extend(text_sets(&message)),
                        Err(message) => *state.error = Some(message),
                    }
                }
            }
        }
    })
}

async fn run_sql(state: &mut ShellState<'_>, sql: &str) {
    match state.connection.run(sql, ROW_CAP).await {
        Ok(sets) => {
            write_sets(state, &sets);
            state.sets.extend(sets);
        }
        Err(error) => {
            if error.is_connection_lost() {
                *state.connection_lost = true;
            }
            *state.error = Some(error.message());
        }
    }
}

fn write_sets(state: &mut ShellState<'_>, sets: &[ResultSet]) {
    if let Some(path) = state.output_file.as_ref()
        && let Err(error) = export::append_sets_to_file(
            path,
            sets,
            Format::parse(state.vars.pset_format()).unwrap_or(Format::Csv),
        )
    {
        *state.error = Some(error);
    }
}

fn append_text(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
    writeln!(file, "{text}").map_err(|error| format!("cannot write {}: {error}", path.display()))
}

fn text_sets(text: &str) -> Vec<ResultSet> {
    let mut set = ResultSet::new("meta".into(), Duration::ZERO);
    set.columns = vec!["meta".into()];
    for line in text.lines() {
        set.rows.push(vec![Some(line.to_owned())]);
    }
    if set.rows.is_empty() {
        set.rows.push(vec![Some(String::new())]);
    }
    vec![set]
}

#[cfg(test)]
mod tests {
    use super::text_sets;

    #[test]
    fn meta_text_becomes_single_column_result() {
        let sets = text_sets("one\ntwo");
        assert_eq!(sets.len(), 1);
        assert_eq!(sets[0].columns, vec!["meta"]);
        assert_eq!(sets[0].rows.len(), 2);
    }
}
