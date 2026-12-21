//! M9 integration: streaming COPY export in constant memory.
//!
//! Gated on `PGX_TEST_URL`. Builds a 5M-row table (or reuses one), exports
//! it via `COPY ... TO STDOUT`, and reports peak RSS against the ceiling.

use pgx_db::{config::ConnectionConfig, copy, exec::DbConnection, meta::Vars, meta::commands};
use std::path::PathBuf;

const ROWS: i64 = 5_000_000;

/// Best-effort RSS reader (Linux): VmHWM from /proc/self/status.
fn peak_rss_kb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    status.lines().find_map(|line| {
        line.strip_prefix("VmHWM:")
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|value| value.parse().ok())
    })
}

async fn run_sql(connection: &DbConnection, sql: &str) -> Result<(), String> {
    for line in pgx_db::meta::parse(sql) {
        if let commands::Outcome::Error(message) =
            commands::execute(Some(connection), &line, None, &mut Vars::default()).await
        {
            return Err(message);
        }
    }
    Ok(())
}

#[tokio::test]
async fn five_million_rows_export_in_constant_memory() {
    let Ok(url) = std::env::var("PGX_TEST_URL") else {
        return;
    };
    let config = ConnectionConfig::from_url(&url).expect("valid PGX_TEST_URL");
    let connection = DbConnection::connect(&config)
        .await
        .expect("connect PGX_TEST_URL");

    // Build the fixture once; later runs reuse it.
    run_sql(
        &connection,
        &format!(
            "create table if not exists big_export (id bigint, payload text);
             do $$
             begin
                 if (select count(*) from big_export) < {ROWS} then
                     truncate big_export;
                     insert into big_export
                     select g, repeat('x', 40)
                     from generate_series(1, {ROWS}) g;
                 end if;
             end $$;"
        ),
    )
    .await
    .expect("fixture build");

    let baseline = peak_rss_kb().unwrap_or(0);
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("big_export.csv");
    let chunks = copy::copy_query_to_file(
        &connection,
        "select id, payload from big_export",
        &out,
        pgx_db::export::Format::Csv,
    )
    .await
    .expect("copy out");

    let peak = peak_rss_kb().unwrap_or(baseline);
    let growth_kb = peak.saturating_sub(baseline);
    println!("chunks={chunks} baseline_rss={baseline}KB peak_rss={peak}KB growth={growth_kb}KB");

    // Constant memory: growth stays under 64 MB regardless of row count.
    assert!(
        growth_kb < 64 * 1024,
        "RSS grew {growth_kb}KB during a {ROWS}-row export"
    );
    assert!(chunks > 0);

    // File sanity: header + row count.
    let text = std::fs::read_to_string(&out).expect("read output");
    assert!(text.starts_with("id,payload\n"));
    assert_eq!(text.lines().count(), ROWS as usize + 1);

    let _ = std::fs::remove_file(&out);
    run_sql(&connection, "drop table if exists big_export")
        .await
        .expect("cleanup");
}
