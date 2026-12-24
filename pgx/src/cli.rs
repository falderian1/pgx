//! CLI one-shot modes: `-c <sql>` and `-f <file>`.
//!
//! These run without the TUI: connect, execute through the same meta
//! pipeline, print results, and exit non-zero on failure. `PG*` env and
//! URL arguments are handled by `ConnectionConfig` as before.

use anyhow::Result;
use pgx_db::{
    config::ConnectionConfig,
    exec::DbConnection,
    history::{History, HistoryEntry, mask_secrets},
    meta::{self, Vars},
    result::ResultSet,
};
use std::{fs, path::PathBuf};

/// Parse `-c`/`-f` flags from raw args, returning the SQL text and a
/// remaining connection argument (URL) if one was given positionally.
pub fn parse_args(args: &[String]) -> Result<Option<CliRun>, String> {
    let mut mode = None;
    let mut positional: Option<String> = None;
    let mut read_only = false;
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
                read_only = true;
                index += 1;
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
        read_only,
    }))
}

pub enum CliMode {
    Command(String),
    File(String),
}

pub struct CliRun {
    pub mode: CliMode,
    pub url: Option<String>,
    /// `--read-only`: reject writes client-side and set the server flag.
    pub read_only: bool,
}

/// Run one-shot CLI mode; `Err(message)` prints to stderr and exits 1.
pub async fn run(run: CliRun) -> anyhow::Result<()> {
    let config = match &run.url {
        Some(url) => ConnectionConfig::from_url(url)
            .map_err(|error| anyhow::anyhow!("invalid connection string: {error}"))?,
        None => ConnectionConfig::from_env_checked()?,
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
            eprintln!("pgx: connect failed: {}", error.message());
            std::process::exit(1);
        }
    };

    if run.read_only
        && let Err(error) = connection.set_read_only().await
    {
        eprintln!("pgx: --read-only not accepted by server: {error}");
        std::process::exit(1);
    }

    // `\set` must take effect before later lines interpolate `:var`, so walk
    // the script line by line and interpolate against the live variable set.
    // Consecutive SQL lines accumulate into one block so multi-line statements
    // still run as a single statement.
    let mut vars = Vars::default();
    let mut failed = false;
    let mut block = String::new();
    let mut sink = HistorySink {
        history: History::default(),
        path: History::default_path(),
        connection_tag: config.masked(),
    };
    let mut output: Option<PathBuf> = None;
    for raw in sql.lines() {
        if raw.trim_start().starts_with('\\') {
            failed = run_sql_block(
                &connection,
                &config,
                &mut vars,
                &mut output,
                &mut block,
                &mut sink,
                run.read_only,
                &mut Vec::new(),
            )
            .await
                || failed;
            for line in &meta::parse_with_vars(raw, &vars.as_map()) {
                match run_line(
                    &connection,
                    &config,
                    &mut vars,
                    &mut output,
                    line,
                    run.read_only,
                    &mut Vec::new(),
                )
                .await
                {
                    Step::Quit => {
                        if failed {
                            std::process::exit(1);
                        }
                        return Ok(());
                    }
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
    failed = run_sql_block(
        &connection,
        &config,
        &mut vars,
        &mut output,
        &mut block,
        &mut sink,
        run.read_only,
        &mut Vec::new(),
    )
    .await
        || failed;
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

/// Everything history recording needs, bundled to keep signatures small.
struct HistorySink {
    history: History,
    path: Option<PathBuf>,
    connection_tag: String,
}

/// Run accumulated SQL lines as one block; returns true on error.
#[allow(clippy::too_many_arguments)]
async fn run_sql_block(
    connection: &DbConnection,
    config: &ConnectionConfig,
    vars: &mut Vars,
    output: &mut Option<PathBuf>,
    block: &mut String,
    sink: &mut HistorySink,
    read_only: bool,
    include_stack: &mut Vec<PathBuf>,
) -> bool {
    if block.trim().is_empty() {
        block.clear();
        return false;
    }
    let sql = std::mem::take(block);
    let line = meta::Line::Sql(sql.clone());
    let started = std::time::Instant::now();
    let failed = matches!(
        run_line(
            connection,
            config,
            vars,
            output,
            &line,
            read_only,
            include_stack
        )
        .await,
        Step::Failed
    );
    let entry = HistoryEntry {
        sql: mask_secrets(&sql),
        connection: sink.connection_tag.clone(),
        at: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        duration_ms: started.elapsed().as_millis() as u64,
        success: !failed,
        error: None,
        rows: None,
        pinned: false,
    };
    sink.history.record(entry.clone());
    if let Some(path) = &sink.path {
        History::append(path, &entry);
    }
    failed
}

/// Execute one parsed line, printing output.
#[allow(clippy::too_many_arguments)]
async fn run_line(
    connection: &DbConnection,
    config: &ConnectionConfig,
    vars: &mut Vars,
    output: &mut Option<std::path::PathBuf>,
    line: &meta::Line,
    read_only: bool,
    include_stack: &mut Vec<PathBuf>,
) -> Step {
    if read_only
        && let meta::Line::Sql(sql) = line
        && crate::guard::is_write(sql)
    {
        eprintln!("pgx: refused in --read-only mode");
        return Step::Failed;
    }
    let outcome = meta::commands::execute(Some(connection), line, Some(config), vars).await;
    match outcome {
        meta::commands::Outcome::Rows(sets) => {
            match output {
                Some(path) => {
                    let format = pgx_db::export::Format::parse(vars.pset_format())
                        .unwrap_or(pgx_db::export::Format::Csv);
                    if let Err(error) = pgx_db::export::append_sets_to_file(path, &sets, format) {
                        eprintln!("pgx: {error}");
                        return Step::Failed;
                    }
                }
                None => {
                    for set in &sets {
                        print_set(set);
                    }
                }
            }
            Step::Ok
        }
        meta::commands::Outcome::Text(text) => {
            match output {
                Some(path) => {
                    if let Err(error) = append_text_to_file(path, &text) {
                        eprintln!("pgx: {error}");
                        return Step::Failed;
                    }
                }
                None => println!("{text}"),
            }
            Step::Ok
        }
        meta::commands::Outcome::Message(text) => {
            println!("{text}");
            Step::Ok
        }
        meta::commands::Outcome::Error(message) => {
            eprintln!("pgx: {message}");
            Step::Failed
        }
        meta::commands::Outcome::Quit => Step::Quit,
        meta::commands::Outcome::Expanded(_) | meta::commands::Outcome::Silent => Step::Ok,
        meta::commands::Outcome::Connect(_) => {
            eprintln!("pgx: \\c is interactive only; pass a connection URL as the first argument");
            Step::Failed
        }
        meta::commands::Outcome::Include(path) => {
            let resolved = match resolve_include(&path, include_stack) {
                Ok(path) => path,
                Err(message) => {
                    eprintln!("pgx: {message}");
                    return Step::Failed;
                }
            };
            let result = match std::fs::read_to_string(&resolved) {
                Ok(text) => {
                    let mut step = Step::Ok;
                    for included in meta::parse_with_vars(&text, &vars.as_map()) {
                        let next = Box::pin(run_line(
                            connection,
                            config,
                            vars,
                            output,
                            &included,
                            read_only,
                            include_stack,
                        ))
                        .await;
                        if !matches!(next, Step::Ok) {
                            step = next;
                            break;
                        }
                    }
                    step
                }
                Err(error) => {
                    eprintln!("pgx: cannot read {path}: {error}");
                    Step::Failed
                }
            };
            include_stack.pop();
            result
        }
        meta::commands::Outcome::Output(path) => {
            let next = path.map(std::path::PathBuf::from);
            if let Some(target) = next.as_ref()
                && let Err(error) = truncate_output(target)
            {
                eprintln!("pgx: {error}");
                return Step::Failed;
            }
            *output = next;
            match output {
                Some(path) => println!("output redirected to {}", path.display()),
                None => println!("output restored to stdout"),
            }
            Step::Ok
        }
        meta::commands::Outcome::Copy(args) => {
            if read_only {
                eprintln!("pgx: \\copy refused in --read-only mode");
                Step::Failed
            } else {
                run_copy(connection, &args).await
            }
        }
        meta::commands::Outcome::Watch(count) => {
            eprintln!("pgx: \\watch {count} is interactive only");
            Step::Failed
        }
        meta::commands::Outcome::Run(_) => {
            eprintln!("pgx: \\g is interactive only; repeat the SQL in the script");
            Step::Failed
        }
        meta::commands::Outcome::Edit => {
            eprintln!("pgx: \\e is interactive only");
            Step::Failed
        }
    }
}

const MAX_INCLUDE_DEPTH: usize = 16;

fn resolve_include(path: &str, stack: &mut Vec<PathBuf>) -> Result<PathBuf, String> {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
    if stack.contains(&resolved) {
        return Err(format!("\\i cycle detected: {}", resolved.display()));
    }
    if stack.len() >= MAX_INCLUDE_DEPTH {
        return Err(format!(
            "\\i nesting too deep (max {MAX_INCLUDE_DEPTH}): {path}"
        ));
    }
    stack.push(resolved.clone());
    Ok(resolved)
}

/// `\copy table from/to 'file' [with (…)]`: client-side CSV.
async fn run_copy(connection: &DbConnection, args: &[String]) -> Step {
    // Shape: <table> from|to '<file>'
    let (Some(table), Some(direction), Some(path)) = (args.first(), args.get(1), args.get(2))
    else {
        eprintln!("pgx: \\copy expects: \\copy table from|to 'file'");
        return Step::Failed;
    };
    let path = path.trim_matches('\'');
    let direction = direction.to_ascii_lowercase();
    let result = if direction == "from" {
        pgx_db::copy::copy_csv_from_file(connection, table, std::path::Path::new(path)).await
    } else if direction == "to" {
        pgx_db::copy::copy_out_to_file(
            connection,
            &format!("COPY {table} TO STDOUT WITH (FORMAT csv, HEADER true)"),
            std::path::Path::new(path),
        )
        .await
    } else {
        eprintln!("pgx: \\copy direction must be from or to");
        return Step::Failed;
    };
    match result {
        Ok(count) => {
            println!("{count} units copied to {path}");
            Step::Ok
        }
        Err(error) => {
            eprintln!("pgx: {error}");
            Step::Failed
        }
    }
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

/// Truncate an `\o` output target, failing clearly when it cannot be created.
fn truncate_output(path: &std::path::Path) -> Result<(), String> {
    std::fs::File::create(path)
        .map(|_| ())
        .map_err(|error| format!("cannot create {}: {error}", path.display()))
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
                let value = row
                    .get(col)
                    .and_then(|cell| cell.as_deref())
                    .unwrap_or("(null)");
                width = width.max(value.chars().count());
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
    use super::{CliMode, MAX_INCLUDE_DEPTH, parse_args, resolve_include};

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

    #[test]
    fn include_cycles_and_depth_are_rejected() {
        let dir = std::env::temp_dir().join(format!(
            "pgx-cli-include-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.sql");
        let b = dir.join("b.sql");
        std::fs::write(&a, "select 1;").unwrap();
        std::fs::write(&b, "select 2;").unwrap();

        let mut stack = Vec::new();
        assert!(resolve_include(a.to_str().unwrap(), &mut stack).is_ok());
        assert!(resolve_include(b.to_str().unwrap(), &mut stack).is_ok());
        assert!(resolve_include(a.to_str().unwrap(), &mut stack).is_err());

        stack.clear();
        for i in 0..MAX_INCLUDE_DEPTH {
            stack.push(dir.join(format!("dummy-{i}.sql")));
        }
        assert!(resolve_include(b.to_str().unwrap(), &mut stack).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
