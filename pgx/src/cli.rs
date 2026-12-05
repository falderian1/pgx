//! CLI one-shot modes: `-c <sql>` and `-f <file>`.
//!
//! These run without the TUI: connect, execute through the same meta
//! pipeline, print results, and exit non-zero on failure. `PG*` env and
//! URL arguments are handled by `ConnectionConfig` as before.

use anyhow::Result;
use pgx_db::{
    config::ConnectionConfig,
    exec::DbConnection,
    meta::{self, Vars},
    result::ResultSet,
};
use std::fs;

/// Parse `-c`/`-f` flags from raw args, returning the SQL text and a
/// remaining connection argument (URL) if one was given positionally.
pub fn parse_args(args: &[String]) -> Result<Option<CliRun>, String> {
    let mut mode = None;
    let mut positional: Option<String> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "-c" => {
                let sql = args
                    .get(index + 1)
                    .ok_or_else(|| "-c requires a SQL argument".to_owned())?;
                mode = Some(CliMode::Command(sql.clone()));
                index += 2;
            }
            "-f" => {
                let path = args
                    .get(index + 1)
                    .ok_or_else(|| "-f requires a file argument".to_owned())?;
                mode = Some(CliMode::File(path.clone()));
                index += 2;
            }
            "--read-only" => {
                // Arrives in M10; rejected here so it cannot silently no-op.
                return Err("--read-only arrives in M10".to_owned());
            }
            other => {
                if other.starts_with('-') {
                    return Err(format!("unknown flag: {other}"));
                }
                if positional.is_none() {
                    positional = Some(other.to_owned());
                }
                index += 1;
            }
        }
    }
    Ok(mode.map(|mode| CliRun {
        mode,
        url: positional,
    }))
}

pub enum CliMode {
    Command(String),
    File(String),
}

pub struct CliRun {
    pub mode: CliMode,
    pub url: Option<String>,
}

/// Run one-shot CLI mode; `Err(message)` prints to stderr and exits 1.
pub async fn run(run: CliRun) -> anyhow::Result<()> {
    let config = match &run.url {
        Some(url) => ConnectionConfig::from_url(url)
            .map_err(|_| anyhow::anyhow!("invalid connection string"))?,
        None => ConnectionConfig::from_env(),
    };

    let sql = match &run.mode {
        CliMode::Command(sql) => sql.clone(),
        CliMode::File(path) => match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) => {
                eprintln!("pgx: cannot read {path}: {error}");
                std::process::exit(1);
            }
        },
    };

    let connection = match DbConnection::connect(&config).await {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("pgx: connect failed: {error}");
            std::process::exit(1);
        }
    };

    // `\set` must take effect before later lines interpolate `:var`, so walk
    // the script line by line and interpolate against the live variable set.
    // Consecutive SQL lines accumulate into one block so multi-line statements
    // still run as a single statement.
    let mut vars = Vars::default();
    let mut failed = false;
    let mut block = String::new();
    for raw in sql.lines() {
        if raw.trim_start().starts_with('\\') {
            failed = run_sql_block(&connection, &config, &mut vars, &mut block).await || failed;
            for line in &meta::parse_with_vars(raw, &vars.as_map()) {
                match run_line(&connection, &config, &mut vars, line).await {
                    Step::Quit => return Ok(()),
                    Step::Failed => failed = true,
                    Step::Ok => {}
                }
            }
        } else {
            if !block.is_empty() {
                block.push('\n');
            }
            block.push_str(&meta::interpolate_line(raw, &vars.as_map()));
        }
    }
    failed = run_sql_block(&connection, &config, &mut vars, &mut block).await || failed;
    if failed {
        std::process::exit(1);
    }
    Ok(())
}

enum Step {
    Ok,
    Failed,
    Quit,
}

/// Run accumulated SQL lines as one block; returns true on error.
async fn run_sql_block(
    connection: &DbConnection,
    config: &ConnectionConfig,
    vars: &mut Vars,
    block: &mut String,
) -> bool {
    if block.trim().is_empty() {
        block.clear();
        return false;
    }
    let line = meta::Line::Sql(std::mem::take(block));
    matches!(
        run_line(connection, config, vars, &line).await,
        Step::Failed
    )
}

/// Execute one parsed line, printing output.
async fn run_line(
    connection: &DbConnection,
    config: &ConnectionConfig,
    vars: &mut Vars,
    line: &meta::Line,
) -> Step {
    let outcome = meta::commands::execute(Some(connection), line, Some(config), vars).await;
    match outcome {
        meta::commands::Outcome::Rows(sets) => {
            for set in &sets {
                print_set(set);
            }
            Step::Ok
        }
        meta::commands::Outcome::Text(text) => {
            println!("{text}");
            Step::Ok
        }
        meta::commands::Outcome::Error(message) => {
            eprintln!("pgx: {message}");
            Step::Failed
        }
        meta::commands::Outcome::Quit => Step::Quit,
        meta::commands::Outcome::Expanded(_) | meta::commands::Outcome::Silent => Step::Ok,
    }
}

/// Print a result set as aligned plain text, psql-style enough for scripts.
fn print_set(set: &ResultSet) {
    if set.columns.is_empty() {
        return;
    }
    let widths: Vec<usize> = set
        .columns
        .iter()
        .enumerate()
        .map(|(col, name)| {
            let mut width = name.len();
            for row in &set.rows {
                if let Some(value) = row.get(col).and_then(|cell| cell.as_deref()) {
                    width = width.max(value.chars().count());
                }
            }
            width
        })
        .collect();

    let header = set
        .columns
        .iter()
        .enumerate()
        .map(|(col, name)| format!("{:>width$}", name, width = widths[col]))
        .collect::<Vec<_>>()
        .join(" | ");
    println!("{header}");
    println!(
        "{}",
        widths
            .iter()
            .map(|width| "-".repeat(*width))
            .collect::<Vec<_>>()
            .join("-+-")
    );
    for row in &set.rows {
        let line = set
            .columns
            .iter()
            .enumerate()
            .map(|(col, _)| {
                let value = row
                    .get(col)
                    .and_then(|cell| cell.clone())
                    .unwrap_or_else(|| "(null)".to_owned());
                format!("{value:>width$}", width = widths[col])
            })
            .collect::<Vec<_>>()
            .join(" | ");
        println!("{line}");
    }
    println!("({} rows)", set.rows.len());
}

#[cfg(test)]
mod tests {
    use super::{CliMode, parse_args};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_dash_c() {
        let parsed = parse_args(&args(&["-c", "select 1"])).unwrap();
        assert!(matches!(parsed.unwrap().mode, CliMode::Command(sql) if sql == "select 1"));
    }

    #[test]
    fn parses_dash_f_with_url() {
        let parsed = parse_args(&args(&["postgres://u@h/db", "-f", "script.sql"])).unwrap();
        let run = parsed.unwrap();
        assert!(matches!(run.mode, CliMode::File(path) if path == "script.sql"));
        assert_eq!(run.url.as_deref(), Some("postgres://u@h/db"));
    }

    #[test]
    fn no_mode_is_interactive() {
        assert!(parse_args(&args(&["postgres://u@h/db"])).unwrap().is_none());
    }

    #[test]
    fn unknown_flag_fails() {
        assert!(parse_args(&args(&["--nope"])).is_err());
    }

    #[test]
    fn missing_value_fails() {
        assert!(parse_args(&args(&["-c"])).is_err());
    }
}
