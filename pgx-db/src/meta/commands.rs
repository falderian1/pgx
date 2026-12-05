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
    /// Text printed as a single-column pseudo-result (echo, conninfo, help).
    Text(String),
    /// Client-side failure (bad arity, unknown command, missing connection).
    Error(String),
    /// `\x`: toggle expanded output (`None`) or set it explicitly.
    Expanded(Option<bool>),
    /// `\q`: quit the app.
    Quit,
    /// Nothing to show.
    Silent,
}

/// Double-quote an identifier and escape embedded quotes.
fn ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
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
        "echo" => Outcome::Text(command.args.join(" ")),
        "timing" => {
            let enabled = !matches!(
                command.args.first().map(String::as_str),
                Some("off") | Some("false")
            );
            vars.set_timing(enabled);
            Outcome::Silent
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
        "dt" => list_relations(connection, "t").await,
        "dv" => list_relations(connection, "v").await,
        "dm" => list_relations(connection, "m").await,
        "di" => list_indexes(connection).await,
        "ds" => list_sequences(connection).await,
        "dn" => list_schemas(connection).await,
        "df" => list_functions(connection).await,
        "du" => list_roles(connection).await,
        "d" | "d+" => describe(connection, &command.args, command.name == "d+").await,
        "help" | "?" => Outcome::Text(help_text()),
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

async fn list_relations(connection: Option<&DbConnection>, kind: &str) -> Outcome {
    let relkinds: Vec<&str> = match kind {
        "t" => vec!["r", "p"],
        "v" => vec!["v"],
        "m" => vec!["m"],
        _ => vec![],
    };
    let list = relkinds
        .iter()
        .map(|k| format!("'{k}'"))
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT n.nspname AS \"Schema\", c.relname AS \"Name\", \
         pg_catalog.pg_get_userbyid(c.relowner) AS \"Owner\" \
         FROM pg_catalog.pg_class c \
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
         WHERE c.relkind IN ({list}) ORDER BY 1, 2"
    );
    match query(connection, &sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

async fn list_indexes(connection: Option<&DbConnection>) -> Outcome {
    let sql = "SELECT n.nspname AS \"Schema\", c.relname AS \"Name\", \
               pg_catalog.pg_get_userbyid(c.relowner) AS \"Owner\" \
               FROM pg_catalog.pg_class c \
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
               WHERE c.relkind IN ('i','I') AND n.nspname NOT IN ('pg_catalog','information_schema') \
               ORDER BY 1, 2";
    match query(connection, sql).await {
        Ok(set) => Outcome::Rows(vec![set]),
        Err(error) => Outcome::Error(error.message()),
    }
}

async fn list_sequences(connection: Option<&DbConnection>) -> Outcome {
    let sql = "SELECT n.nspname AS \"Schema\", c.relname AS \"Name\", \
               pg_catalog.pg_get_userbyid(c.relowner) AS \"Owner\" \
               FROM pg_catalog.pg_class c \
               JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
               WHERE c.relkind = 'S' ORDER BY 1, 2";
    match query(connection, sql).await {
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

async fn list_functions(connection: Option<&DbConnection>) -> Outcome {
    let sql = "SELECT n.nspname AS \"Schema\", p.proname AS \"Name\", \
               pg_catalog.pg_get_function_arguments(p.oid) AS \"Arguments\", \
               pg_catalog.pg_get_userbyid(p.proowner) AS \"Owner\" \
               FROM pg_catalog.pg_proc p \
               JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace \
               ORDER BY 1, 2";
    match query(connection, sql).await {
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

/// `\d [name]` / `\d+ name`: list or detail for a relation.
async fn describe(connection: Option<&DbConnection>, args: &[String], plus: bool) -> Outcome {
    let Some(connection) = connection else {
        return Outcome::Error("not connected".into());
    };
    match args.first() {
        None => match list_relations(Some(connection), "t").await {
            Outcome::Rows(sets) => Outcome::Rows(sets),
            other => other,
        },
        Some(name) => {
            let (schema, relname) = split_name(name);
            let sql = if plus {
                format!(
                    "SELECT a.attnum AS \"Column\", \
                     pg_catalog.format_type(a.atttypid, a.atttypmod) AS \"Type\", \
                     CASE WHEN a.attnotnull THEN 'not null' ELSE '' END AS \"Nullable\", \
                     pg_catalog.pg_get_expr(d.adbin, d.adrelid) AS \"Default\" \
                     FROM pg_catalog.pg_attribute a \
                     LEFT JOIN pg_catalog.pg_attrdef d \
                       ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
                     WHERE a.attrelid = {rel}::regclass \
                       AND a.attnum > 0 AND NOT a.attisdropped \
                     ORDER BY a.attnum",
                    rel = rel_literal(&schema, &relname)
                )
            } else {
                format!(
                    "SELECT a.attname AS \"Column\", \
                     pg_catalog.format_type(a.atttypid, a.atttypmod) AS \"Type\" \
                     FROM pg_catalog.pg_attribute a \
                     WHERE a.attrelid = {rel}::regclass \
                       AND a.attnum > 0 AND NOT a.attisdropped \
                     ORDER BY a.attnum",
                    rel = rel_literal(&schema, &relname)
                )
            };
            match query(Some(connection), &sql).await {
                Ok(set) => Outcome::Rows(vec![set]),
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

/// regclass literal for a relation, quoted so injections stay inert.
fn rel_literal(schema: &Option<String>, relname: &str) -> String {
    let name = match schema {
        Some(schema) => format!("{}.{}", ident(schema), ident(relname)),
        None => ident(relname),
    };
    format!("'{}'", name.replace('\'', "''"))
}

pub fn help_text() -> String {
    [
        "\\l list databases        :connect <url> switch connection",
        "\\dt tables                \\dv views           \\dm materialized views",
        "\\di indexes               \\ds sequences       \\dn schemas",
        "\\df functions             \\du roles           \\d [name] relation detail",
        "\\x toggle expanded        \\timing toggle      \\conninfo connection info",
        "\\set / \\unset variables   \\echo text          \\q quit",
        "SQL lines run normally; :var interpolates in SQL and backslash commands.",
    ]
    .join("\n")
}
