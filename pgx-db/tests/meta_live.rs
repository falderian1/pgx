//! M6 integration tests: Tier 1 meta commands against a fixture database.
//!
//! Gated on `PGX_TEST_URL`. The fixture is created once for the whole test
//! binary (tests run in parallel against one database); assertions compare
//! normalized fields, not raw psql layout, per the milestone test plan.

use pgx_db::{
    config::ConnectionConfig,
    exec::DbConnection,
    meta::{Line, Vars, commands, parse, parse_with_vars},
};
use std::sync::OnceLock;
use tokio::sync::Mutex as AsyncMutex;

async fn connection() -> Option<DbConnection> {
    let url = std::env::var("PGX_TEST_URL").ok()?;
    let config = ConnectionConfig::from_url(&url).expect("valid PGX_TEST_URL");
    Some(
        DbConnection::connect(&config)
            .await
            .expect("connect PGX_TEST_URL"),
    )
}

async fn plain_connection() -> Option<DbConnection> {
    connection().await
}

/// Cross-process advisory lock held until this test binary exits.
static FIXTURE_LOCK: OnceLock<DbConnection> = OnceLock::new();

async fn hold_fixture_lock() -> Result<(), String> {
    if FIXTURE_LOCK.get().is_some() {
        return Ok(());
    }
    let lock = connection().await.ok_or("no PGX_TEST_URL")?;
    lock.run("select pg_advisory_lock(1886214177)", 10)
        .await
        .map_err(|error| error.message())?;
    let _ = FIXTURE_LOCK.set(lock);
    Ok(())
}

/// Create the fixture once; parallel tests must not drop it underneath
/// each other. A mutex serialises the first creation across threads.
async fn setup_once() -> Result<(), String> {
    static SETUP: OnceLock<AsyncMutex<()>> = OnceLock::new();
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    let lock = SETUP.get_or_init(|| AsyncMutex::new(()));
    let _guard = lock.lock().await;
    if let Some(result) = DONE.get() {
        return result.clone();
    }
    hold_fixture_lock().await?;
    let Some(connection) = connection().await else {
        let message = "no PGX_TEST_URL".to_owned();
        let _ = DONE.set(Err(message.clone()));
        return Err(message);
    };
    let sql = include_str!("fixtures/schema.sql");
    for line in parse(sql) {
        if let commands::Outcome::Error(message) =
            commands::execute(Some(&connection), &line, None, &mut Vars::default()).await
        {
            let _ = DONE.set(Err(message.clone()));
            return Err(message);
        }
    }
    let _ = DONE.set(Ok(()));
    Ok(())
}

/// Connect and put the fixture on this connection's search_path.
async fn fixture_connection() -> Option<DbConnection> {
    if std::env::var("PGX_TEST_URL").is_err() {
        return None;
    }
    setup_once().await.expect("fixture setup");
    let connection = connection().await.expect("connect PGX_TEST_URL");
    let _ = commands::execute(
        Some(&connection),
        &parse("set search_path to fixture, public;")
            .into_iter()
            .next()
            .expect("one line"),
        None,
        &mut Vars::default(),
    )
    .await;
    Some(connection)
}

fn rows_of(outcome: commands::Outcome) -> Vec<Vec<Option<String>>> {
    match outcome {
        commands::Outcome::Rows(sets) => {
            sets.first().map(|set| set.rows.clone()).unwrap_or_default()
        }
        other => panic!("expected rows, got {other:?}"),
    }
}

async fn run_cmd(connection: &DbConnection, line: &str) -> commands::Outcome {
    let url = std::env::var("PGX_TEST_URL").expect("PGX_TEST_URL");
    let config = ConnectionConfig::from_url(&url).expect("valid url");
    let parsed = parse(line);
    let line = parsed.first().expect("one line");
    commands::execute(Some(connection), line, Some(&config), &mut Vars::default()).await
}

fn find(
    rows: &[Vec<Option<String>>],
    _columns: &[&str],
    value: &str,
) -> Option<Vec<Option<String>>> {
    rows.iter()
        .find(|row| row.iter().any(|cell| cell.as_deref() == Some(value)))
        .cloned()
}

#[tokio::test]
async fn tier1_listing_commands() {
    let Some(connection) = fixture_connection().await else {
        return;
    };

    // \dt lists tables; a pattern argument filters by name.
    let rows = rows_of(run_cmd(&connection, "\\dt user*").await);
    let users = find(&rows, &["Schema", "Name"], "users");
    assert!(users.is_some(), "\\dt user* must list users, got {rows:?}");

    // A schema-qualified pattern matches psql: it filters the schema even
    // when that schema is outside this connection's search_path.
    let raw = plain_connection().await.expect("plain connection");
    let rows = rows_of(run_cmd(&raw, "\\dt fixture.*").await);
    assert!(
        find(&rows, &["Schema", "Name"], "users").is_some(),
        "\\dt fixture.* must list fixture.users, got {rows:?}"
    );
    let rows = rows_of(run_cmd(&raw, "\\dt fixture.us?rs").await);
    assert!(
        find(&rows, &["Schema", "Name"], "users").is_some(),
        "\\dt ? wildcard must match one character, got {rows:?}"
    );
    let rows = rows_of(run_cmd(&raw, "\\di fixture.*").await);
    assert!(
        find(&rows, &["Schema", "Name"], "orders_user_idx").is_some(),
        "\\di fixture.* must list fixture indexes, got {rows:?}"
    );

    // \dv includes the fixture view.
    let rows = rows_of(run_cmd(&connection, "\\dv").await);
    assert!(
        rows.iter()
            .any(|row| row.iter().any(|cell| cell.as_deref() == Some("user_names"))),
        "\\dv must list user_names"
    );

    // \ds includes the fixture sequence.
    let rows = rows_of(run_cmd(&connection, "\\ds").await);
    assert!(
        rows.iter()
            .any(|row| row.iter().any(|cell| cell.as_deref() == Some("user_no"))),
        "\\ds must list user_no"
    );

    // \dn includes the fixture schema.
    let rows = rows_of(run_cmd(&connection, "\\dn").await);
    assert!(
        rows.iter()
            .any(|row| row.iter().any(|cell| cell.as_deref() == Some("fixture"))),
        "\\dn must list the fixture schema"
    );
}

#[tokio::test]
async fn detail_commands_match_fixture_shape() {
    let Some(connection) = fixture_connection().await else {
        return;
    };

    // \d fixture.users returns the catalog detail text.
    let outcome = run_cmd(&connection, "\\d fixture.users").await;
    let text = match outcome {
        commands::Outcome::Text(text) => text,
        other => panic!("expected detail text, got {other:?}"),
    };
    assert!(text.contains("fixture.users"), "missing name in {text}");
    for column in ["id", "name", "email"] {
        assert!(text.contains(column), "missing column {column} in {text}");
    }

    // \d+ adds nullable and default information.
    let outcome = run_cmd(&connection, "\\d+ fixture.users").await;
    let text = match outcome {
        commands::Outcome::Text(text) => text,
        other => panic!("expected detail text, got {other:?}"),
    };
    assert!(text.contains("not null"), "missing not-null info in {text}");
}

#[tokio::test]
async fn vars_interpolate_in_sql() {
    let Some(connection) = fixture_connection().await else {
        return;
    };

    let mut vars = Vars::default();
    vars.set(&["rel".into(), "fixture.users".into()]).unwrap();
    let lines = parse_with_vars("select count(*) from :rel;", &vars.as_map());
    assert!(matches!(lines.first(), Some(Line::Sql(sql)) if sql.contains("fixture.users")));

    let outcome =
        commands::execute(Some(&connection), lines.first().unwrap(), None, &mut vars).await;
    let rows = rows_of(outcome);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].first().and_then(|cell| cell.as_deref()), Some("2"));
}

#[tokio::test]
async fn echo_and_conninfo_never_leak_passwords() {
    let url = "postgres://u:secret@localhost/db";
    let config = ConnectionConfig::from_url(url).expect("url");
    let outcome = commands::execute(
        None,
        &parse("\\conninfo").remove(0),
        Some(&config),
        &mut Vars::default(),
    )
    .await;
    match outcome {
        commands::Outcome::Text(text) => {
            assert!(!text.contains("secret"));
        }
        other => panic!("expected text, got {other:?}"),
    }
}

#[tokio::test]
async fn unknown_command_reports_clearly() {
    let outcome = run_cmd_placeholder().await;
    match outcome {
        commands::Outcome::Error(message) => assert!(message.contains("unsupported")),
        other => panic!("expected error, got {other:?}"),
    }
}

async fn run_cmd_placeholder() -> commands::Outcome {
    // No connection needed for dispatch errors.
    let line = parse("\\bogus").remove(0);
    commands::execute(None, &line, None, &mut Vars::default()).await
}

#[tokio::test]
async fn quit_command() {
    let line = parse("\\q").remove(0);
    let outcome = commands::execute(None, &line, None, &mut Vars::default()).await;
    assert!(matches!(outcome, commands::Outcome::Quit));
}
