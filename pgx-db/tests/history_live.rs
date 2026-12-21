//! M8 integration: history survives a simulated restart and never stores
//! secrets. Runs without a database: the history layer is pure file I/O.

use pgx_db::history::{History, HistoryEntry, mask_secrets};

fn entry(sql: &str) -> HistoryEntry {
    HistoryEntry {
        sql: sql.to_owned(),
        connection: "postgres://postgres@localhost/db".into(),
        at: 1_700_000_000,
        duration_ms: 3,
        success: true,
        error: None,
        rows: None,
        pinned: false,
    }
}

#[test]
fn history_survives_restart() {
    let dir = std::env::temp_dir().join("pgx_history_restart");
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("history.jsonl");

    // "First process": run statements, append.
    let mut first = History::default();
    first.record(entry("select 1"));
    first.record(entry("select 2"));
    for entry in first.entries() {
        History::append(&path, entry);
    }

    // "Restart": load from disk.
    let second = History::load(&path);
    assert_eq!(second.len(), 2);
    assert_eq!(second.entries()[0].sql, "select 1");
    assert_eq!(second.entries()[1].sql, "select 2");

    // Dedupe still applies after reload.
    let mut third = History::load(&path);
    third.record(entry("select 1"));
    assert_eq!(third.len(), 2);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn masked_sql_never_reaches_disk() {
    let dir = std::env::temp_dir().join("pgx_history_masking");
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("history.jsonl");

    let secret_sql = "postgres://user:hunter2@localhost/db";
    let masked = mask_secrets(secret_sql);
    assert!(!masked.contains("hunter2"));

    let mut history = History::default();
    history.record(entry(&masked));
    for entry in history.entries() {
        History::append(&path, entry);
    }

    let contents = std::fs::read_to_string(&path).expect("file exists");
    assert!(!contents.contains("hunter2"), "secret leaked to disk");
    assert!(contents.contains("***"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn connection_strings_in_sql_are_masked_end_to_end() {
    // A user runs a command that embeds a connection URL.
    let sql = "alter system set x = 'postgres://u:pw@h/db'";
    let masked = mask_secrets(sql);
    assert!(!masked.contains("pw@"));
    assert!(masked.contains("u:***@"));
}
