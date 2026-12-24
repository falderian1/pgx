//! Tier 1 psql commands implemented natively over `pg_catalog`.
//!
//! Each command produces zero or more [`ResultSet`]s (shown in the results
//! pane) or an inline status/error string. Commands never touch UI state;
//! the caller decides where output goes.

use super::{MetaCommand, Vars, parse::Line};
use crate::{config::ConnectionConfig, error::DbError, exec::DbConnection, result::ResultSet};
use std::time::Duration;

/// Outcome of executing one parsed line.
#[derive(Debug)]
pub enum Outcome {
    /// Table output for the results pane.
    Rows(Vec<ResultSet>),
    /// Text output that follows `\o` redirection (`\conninfo`, relation detail).
    Text(String),
    /// Status chatter printed to the terminal even while `\o` redirects
    /// (`\echo`, `\timing`, `\?`, `\pset`).
    Message(String),
    /// Client-side failure (bad arity, unknown command, missing connection).
    Error(String),
    /// `\x`: toggle expanded output (`None`) or set it explicitly.
    Expanded(Option<bool>),
    /// `\c`: reconnect with a new connection string.
    Connect(String),
    /// `\i`: run SQL from a file.
    Include(String),
    /// `\o`: redirect output to a file (`-` restores stdout).
    Output(Option<String>),
    /// `\watch N`: re-run the previous query N times.
    Watch(u32),
    /// `\e`: open `$EDITOR` on the current buffer (interactive only).
    Edit,
    /// `\copy`: client-side CSV import or export; the caller runs the
    /// streaming COPY against the parsed arguments.
    Copy(Vec<String>),
    /// `\g` / `\gx`: re-run the last SQL statement; `true` forces expanded
    /// output.
    Run(bool),
    /// `\q`: quit the app.
    Quit,
    /// Nothing to show.
    Silent,
}

fn table(command_tag: &str, columns: &[&str], rows: Vec<Vec<Option<String>>>) -> ResultSet {
    let mut set = ResultSet::new(command_tag.to_owned(), Duration::from_secs(0));
    set.columns = columns.iter().map(|c| (*c).to_owned()).collect();
    set.rows = rows;
    set
}

/// Execute one parsed line against the connection.
pub async fn execute(
    connection: Option<&DbConnection>,
    line: &Line,
    config: Option<&ConnectionConfig>,
    vars: &mut Vars,
) -> Outcome {
    match line {
        Line::Sql(sql) => match connection {
            Some(connection) => match connection.run(sql, 50_000).await {
                Ok(sets) => Outcome::Rows(sets),
                Err(error) => Outcome::Error(error.message()),
            },
            None => Outcome::Error("not connected".into()),
        },
        Line::Meta(command) => run_meta(connection, config, vars, command).await,
    }
}

async fn run_meta(
    connection: Option<&DbConnection>,
    config: Option<&ConnectionConfig>,
    vars: &mut Vars,
    command: &MetaCommand,
) -> Outcome {
    match command.name.as_str() {
        "q" | "quit" => Outcome::Quit,
        "echo" => Outcome::Message(command.args.join(" ")),
        "timing" => {
            let enabled = !matches!(
                command.args.first().map(String::as_str),
                Some("off") | Some("false")
            );
            vars.set_timing(enabled);
            Outcome::Message(format!("Timing is {}.", if enabled { "on" } else { "off" }))
        }
        "conninfo" => match config {
            Some(config) => Outcome::Text(format!(
                "You are connected to database \"{}\" as user \"{}\" on {}:{} (sslmode {}).",
                config.dbname,
                config.user,
                config.host,
                config.port,
                ssl_name(config)
            )),
            None => Outcome::Error("not connected".into()),
        },
        "set" => match vars.set(&command.args) {
            Ok(()) => Outcome::Silent,
            Err(message) => Outcome::Error(message),
        },
        "unset" => match vars.unset(&command.args) {
            Ok(()) => Outcome::Silent,
            Err(message) => Outcome::Error(message),
        },
        "x" => Outcome::Expanded(match command.args.first().map(String::as_str) {
            None | Some("auto") => None,
            Some("on" | "true") => Some(true),
            Some("off" | "false") => Some(false),
            Some(other) => return Outcome::Error(format!("\\x: unknown argument '{other}'")),
        }),
        "l" => list(connection).await,
        "c" => match command.args.join(" ") {
            args if args.is_empty() => {
                Outcome::Error("\\c requires a connection string or database name".into())
            }
            args => Outcome::Connect(args),
        },
        "dt" => list_relations(connection, "t", command.args.first()).await,
        "dv" => list_relations(connection, "v", command.args.first()).await,
        "dm" => list_relations(connection, "m", command.args.first()).await,
        "di" => list_indexes(connection, command.args.first()).await,
        "ds" => list_relations(connection, "S", command.args.first()).await,
        "dn" => list_schemas(connection).await,
        "df" => list_functions(connection, command.args.first()).await,
        "du" => list_roles(connection).await,
        "d" | "d+" => describe(connection, &command.args, command.name == "d+").await,
        "help" | "?" => Outcome::Message(help_text()),
        "i" => match command.args.first() {
            Some(path) => Outcome::Include(path.clone()),
            None => Outcome::Error("\\i requires a file path".into()),
        },
        "o" => match command.args.first() {
            None => Outcome::Output(None),
            Some(path) if path == "-" => Outcome::Output(None),
            Some(path) => Outcome::Output(Some(path.clone())),
        },
        "watch" => match command.args.first() {
            None => Outcome::Watch(2),
            Some(value) => match value.parse::<u32>() {
                Ok(count) if count > 0 => Outcome::Watch(count),
                _ => Outcome::Error("\\watch requires a positive number".into()),
            },
        },
        "e" => Outcome::Edit,
        "copy" => {
            if command.args.is_empty() {
                Outcome::Error("\\copy requires a COPY statement".into())
            } else {
                Outcome::Copy(command.args.clone())
            }
        }
        "pset" => match command.args.first() {
            None => Outcome::Error("\\pset requires name [value]".into()),
            Some(name) => {
                let value = command.args.get(1).map(String::as_str);
                match vars.set_pset(name, value) {
                    Ok(text) => Outcome::Message(text),
                    Err(message) => Outcome::Error(message),
                }
            }
        },
        "g" => Outcome::Run(false),
        "gx" => Outcome::Run(true),
        other => Outcome::Error(format!("unsupported command \\{other} (see \\?)")),
    }
}

fn ssl_name(config: &ConnectionConfig) -> &'static str {
    match config.sslmode {
        crate::config::SslMode::Disable => "disable",
        crate::config::SslMode::Prefer => "prefer",
        crate::config::SslMode::Require => "require",
        crate::config::SslMode::VerifyFull => "verify-full",
    }
}

async fn query(connection: Option<&DbConnection>, sql: &str) -> Result<ResultSet, DbError> {
    let connection = connection.ok_or_else(|| DbError::Message("not connected".into()))?;
    let sets = connection.run(sql, 50_000).await?;
    Ok(sets
        .into_iter()
        .next()
        .unwrap_or_else(|| table("(no rows)", &["result"], Vec::new())))
}

async fn list(connection: Option<&DbConnection>) -> Outcome {
    let sql = "SELECT d.datname AS \"Name\", \
               pg_catalog.pg_get_userbyid(d.datdba) AS \"Owner\", \
               pg_catalog.pg_encoding_to_char(d.encoding) AS \"Encoding\" \
               FROM pg_catalog.pg_database d ORDER BY 1";
    match query(connection, sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

/// `\dt` / `\dv` / `\dm` / `\ds`: visible relations, optionally filtered by
/// a name pattern. Like psql, the argument is a pattern, not a schema name;
/// relations outside `search_path` stay hidden.
/// Build a psql name-pattern filter. When the argument contains a dot,
/// the part before it filters the schema and visibility is relaxed, matching
/// psql's `\dt schema.name` behavior; otherwise the argument filters the
/// object name within the visible `search_path`.
fn name_filter(
    schema_expr: &str,
    name_expr: &str,
    visibility: &str,
    arg: Option<&String>,
) -> String {
    match arg {
        None => visibility.to_owned(),
        Some(pattern) => match split_name(pattern) {
            (Some(schema), name) => format!(
                "{schema_expr} LIKE {} AND {name_expr} LIKE {}",
                like_pattern(&schema),
                like_pattern(&name)
            ),
            (None, name) => format!("{visibility} AND {name_expr} LIKE {}", like_pattern(&name)),
        },
    }
}

async fn list_relations(
    connection: Option<&DbConnection>,
    kind: &str,
    arg: Option<&String>,
) -> Outcome {
    let relkinds: &[&str] = match kind {
        "t" => &["r", "p"],
        "v" => &["v"],
        "m" => &["m"],
        "S" => &["S"],
        _ => return Outcome::Error(format!("unknown relation kind '{kind}'")),
    };
    let list = relkinds
        .iter()
        .map(|k| format!("'{k}'"))
        .collect::<Vec<_>>()
        .join(",");
    let filter = name_filter("n.nspname", "c.relname", VISIBILITY, arg);
    let sql = format!(
        "SELECT n.nspname AS \"Schema\", c.relname AS \"Name\", \
         pg_catalog.pg_get_userbyid(c.relowner) AS \"Owner\" \
         FROM pg_catalog.pg_class c \
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
         WHERE c.relkind IN ({list}) \
           AND n.nspname NOT IN ('pg_catalog', 'information_schema') \
           AND ({filter}) \
         ORDER BY 1, 2",
        list = list,
        filter = filter,
    );
    match query(connection, &sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

async fn list_indexes(connection: Option<&DbConnection>, arg: Option<&String>) -> Outcome {
    let filter = name_filter(
        "n.nspname",
        "ic.relname",
        "pg_catalog.pg_table_is_visible(ic.oid)",
        arg,
    );
    let sql = format!(
        "SELECT n.nspname AS \"Schema\", ic.relname AS \"Name\", \
         pg_catalog.pg_get_userbyid(tc.relowner) AS \"Owner\" \
         FROM pg_catalog.pg_index i \
         JOIN pg_catalog.pg_class ic ON ic.oid = i.indexrelid \
         JOIN pg_catalog.pg_class tc ON tc.oid = i.indrelid \
         JOIN pg_catalog.pg_namespace n ON n.oid = ic.relnamespace \
         WHERE n.nspname NOT IN ('pg_catalog', 'information_schema') \
           AND ({filter}) \
         ORDER BY 1, 2",
        filter = filter,
    );
    match query(connection, &sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

async fn list_schemas(connection: Option<&DbConnection>) -> Outcome {
    let sql = "SELECT n.nspname AS \"Name\", pg_catalog.pg_get_userbyid(n.nspowner) AS \"Owner\" \
               FROM pg_catalog.pg_namespace n ORDER BY 1";
    match query(connection, sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

async fn list_functions(connection: Option<&DbConnection>, arg: Option<&String>) -> Outcome {
    let filter = name_filter(
        "n.nspname",
        "p.proname",
        "pg_catalog.pg_function_is_visible(p.oid)",
        arg,
    );
    let sql = format!(
        "SELECT n.nspname AS \"Schema\", p.proname AS \"Name\", \
         pg_catalog.pg_get_function_arguments(p.oid) AS \"Arguments\", \
         pg_catalog.pg_get_userbyid(p.proowner) AS \"Owner\" \
         FROM pg_catalog.pg_proc p \
         JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
         WHERE n.nspname NOT IN ('pg_catalog', 'information_schema') \
           AND ({filter}) \
         ORDER BY 1, 2",
        filter = filter,
    );
    match query(connection, &sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

async fn list_roles(connection: Option<&DbConnection>) -> Outcome {
    let sql = "SELECT r.rolname AS \"Name\", r.rolsuper AS \"Super\", r.rolcreatedb AS \"Create DB\" \
               FROM pg_catalog.pg_roles r ORDER BY 1";
    match query(connection, sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

/// `\d [name]` / `\d+ name`: list relations, or reuse the catalog detail text.
async fn describe(connection: Option<&DbConnection>, args: &[String], plus: bool) -> Outcome {
    let Some(connection) = connection else {
        return Outcome::Error("not connected".into());
    };
    match args.first() {
        None => list_relations(Some(connection), "t", args.first()).await,
        Some(name) => {
            let (schema, relname) = split_name(name);
            match connection
                .detail_by_name(schema.as_deref(), &relname, plus)
                .await
            {
                Ok(text) => Outcome::Text(text),
                Err(error) => Outcome::Error(error.message()),
            }
        }
    }
}

/// `ns.name` → (schema, relation); bare names go to `search_path` default.
fn split_name(name: &str) -> (Option<String>, String) {
    match name.split_once('.') {
        Some((schema, rel)) => (Some(schema.to_owned()), rel.to_owned()),
        None => (None, name.to_owned()),
    }
}

/// psql's visibility test: `pg_table_is_visible` covers every relkind here.
const VISIBILITY: &str = "pg_catalog.pg_table_is_visible(c.oid)";

/// `\dt` / `\dv` / `\dm` / `\ds` pattern: `*` becomes `%`, `?` becomes
/// `_`, quotes doubled. A leading `schema.` part filters the schema too.
fn like_pattern(pattern: &str) -> String {
    format!(
        "'{}'",
        pattern
            .replace('\'', "''")
            .replace('*', "%")
            .replace('?', "_")
    )
}

pub fn help_text() -> String {
    [
        "\\l list databases        :connect <url> switch connection",
        "\\dt tables                \\dv views           \\dm materialized views",
        "\\di indexes               \\ds sequences       \\dn schemas",
        "\\df functions             \\du roles           \\d [name] relation detail",
        "\\x toggle expanded        \\timing toggle      \\conninfo connection info",
        "\\set / \\unset variables   \\echo text          \\q quit",
        "\\copy table from/to file  \\o [file] output    \\i file run script",
        "\\watch N repeat query     \\pset name value    \\e open $EDITOR",
        "\\g / \\gx re-run last query (\\gx expanded)",
        "SQL lines run normally; :var interpolates in SQL and backslash commands.",
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::{Outcome, run_meta, split_name};
    use crate::meta::{MetaCommand, Vars};

    fn command(name: &str, args: &[&str]) -> MetaCommand {
        MetaCommand {
            name: name.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        }
    }

    async fn run(name: &str, args: &[&str]) -> (Outcome, Vars) {
        let mut vars = Vars::default();
        let outcome = run_meta(None, None, &mut vars, &command(name, args)).await;
        (outcome, vars)
    }

    #[test]
    fn split_name_uses_first_dot() {
        assert_eq!(split_name("users"), (None, "users".to_owned()));
        assert_eq!(
            split_name("public.users"),
            (Some("public".to_owned()), "users".to_owned())
        );
        assert_eq!(
            split_name("a.b.c"),
            (Some("a".to_owned()), "b.c".to_owned())
        );
    }

    #[tokio::test]
    async fn quit_is_reported() {
        assert!(matches!(run("q", &[]).await.0, Outcome::Quit));
        assert!(matches!(run("quit", &[]).await.0, Outcome::Quit));
    }

    #[tokio::test]
    async fn echo_joins_arguments() {
        match run("echo", &["hello", "world"]).await.0 {
            Outcome::Message(text) => assert_eq!(text, "hello world"),
            other => panic!("expected message, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn unknown_command_is_a_clear_error() {
        match run("nope", &[]).await.0 {
            Outcome::Error(message) => assert!(message.contains("unsupported")),
            other => panic!("expected error, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn set_and_unset_require_a_name() {
        assert!(matches!(run("set", &[]).await.0, Outcome::Error(_)));
        assert!(matches!(run("unset", &[]).await.0, Outcome::Error(_)));
        let (outcome, vars) = run("set", &["rel", "users"]).await;
        assert!(matches!(outcome, Outcome::Silent));
        assert_eq!(vars.get("rel"), Some("users"));
    }

    #[tokio::test]
    async fn x_maps_arguments_to_expanded_state() {
        assert!(matches!(run("x", &[]).await.0, Outcome::Expanded(None)));
        assert!(matches!(
            run("x", &["on"]).await.0,
            Outcome::Expanded(Some(true))
        ));
        assert!(matches!(
            run("x", &["false"]).await.0,
            Outcome::Expanded(Some(false))
        ));
        assert!(matches!(run("x", &["bogus"]).await.0, Outcome::Error(_)));
    }

    #[tokio::test]
    async fn timing_reports_and_stores_the_flag() {
        let (outcome, vars) = run("timing", &[]).await;
        assert!(matches!(outcome, Outcome::Message(text) if text == "Timing is on."));
        assert!(vars.timing());
        let (outcome, vars) = run("timing", &["off"]).await;
        assert!(matches!(outcome, Outcome::Message(text) if text == "Timing is off."));
        assert!(!vars.timing());
    }

    #[tokio::test]
    async fn catalog_commands_need_a_connection() {
        for name in ["l", "dt", "dv", "dm", "di", "ds", "dn", "df", "du"] {
            match run(name, &[]).await.0 {
                Outcome::Error(message) => assert_eq!(message, "not connected"),
                other => panic!("\\{name}: expected not connected, got {other:?}"),
            }
        }
        assert!(matches!(run("d", &["users"]).await.0, Outcome::Error(_)));
        assert!(matches!(run("conninfo", &[]).await.0, Outcome::Error(_)));
    }

    #[tokio::test]
    async fn g_and_gx_map_to_run() {
        assert!(matches!(run("g", &[]).await.0, Outcome::Run(false)));
        assert!(matches!(run("gx", &[]).await.0, Outcome::Run(true)));
    }

    #[tokio::test]
    async fn pset_sets_display_options_and_reports_errors() {
        let mut vars = Vars::default();
        let outcome = run_meta(None, None, &mut vars, &command("pset", &["format", "tsv"])).await;
        assert!(matches!(outcome, Outcome::Message(text) if text == "format = tsv"));
        assert_eq!(vars.pset_format(), "tsv");
        let outcome = run_meta(None, None, &mut vars, &command("pset", &["null", "∅"])).await;
        assert!(matches!(outcome, Outcome::Message(_)));
        assert_eq!(vars.pset_null(), "∅");
        let outcome = run_meta(None, None, &mut vars, &command("pset", &["border", "2"])).await;
        assert!(matches!(outcome, Outcome::Message(_)));
        assert_eq!(vars.pset_border(), 2);
        assert!(matches!(
            run("pset", &["format", "bogus"]).await.0,
            Outcome::Error(_)
        ));
        assert!(matches!(run("pset", &[]).await.0, Outcome::Error(_)));
    }

    #[tokio::test]
    async fn watch_o_and_edit_map_to_outcomes() {
        assert!(matches!(run("watch", &["2"]).await.0, Outcome::Watch(2)));
        assert!(matches!(run("watch", &[]).await.0, Outcome::Watch(2)));
        assert!(matches!(run("watch", &["0"]).await.0, Outcome::Error(_)));
        assert!(matches!(run("o", &[]).await.0, Outcome::Output(None)));
        assert!(matches!(run("o", &["-"]).await.0, Outcome::Output(None)));
        assert!(matches!(
            run("o", &["out.csv"]).await.0,
            Outcome::Output(Some(path)) if path == "out.csv"
        ));
        assert!(matches!(run("e", &[]).await.0, Outcome::Edit));
    }

    #[tokio::test]
    async fn help_lists_commands() {
        match run("?", &[]).await.0 {
            Outcome::Message(text) => assert!(text.contains("\\dt")),
            other => panic!("expected message, got {other:?}"),
        }
    }
}
