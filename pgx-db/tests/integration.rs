use pgx_db::{config::ConnectionConfig, exec::DbConnection, splitter};
use std::{env, time::Duration};
use tokio::time::Instant;

async fn connection() -> Option<DbConnection> {
    let url = env::var("PGX_TEST_URL").ok()?;
    let config = ConnectionConfig::from_url(&url).expect("valid PGX_TEST_URL");
    Some(
        DbConnection::connect(&config)
            .await
            .expect("connect PGX_TEST_URL"),
    )
}

#[tokio::test]
async fn mixed_multi_statement_script() {
    let Some(connection) = connection().await else {
        return;
    };
    let script = "select 1;\nselect 'a;b' as text; -- comment;\nselect 2;";
    let statements = splitter::split(script);
    assert_eq!(statements.len(), 3);

    let mut counter = 0;
    for statement in statements {
        let sets = connection
            .run(&statement.sql, 100)
            .await
            .expect("statement succeeds");
        assert!(!sets.is_empty());
        counter += sets.len();
    }
    assert_eq!(counter, 3);
}

#[tokio::test]
async fn zero_row_select_preserves_columns() {
    let Some(connection) = connection().await else {
        return;
    };
    let sets = connection
        .run("select 1 as a, 'x' as b where false", 100)
        .await
        .expect("zero-row query succeeds");
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].columns, ["a", "b"]);
    assert!(sets[0].rows.is_empty());
}

#[tokio::test]
async fn cancel_pg_sleep_under_200ms() {
    let Some(connection) = connection().await else {
        return;
    };
    let worker = connection.clone();

    let started = Instant::now();
    let task = tokio::spawn(async move { worker.run("select pg_sleep(30)", 10).await });

    tokio::time::sleep(Duration::from_millis(50)).await;
    connection.cancel();

    let result = tokio::time::timeout(Duration::from_millis(200), task)
        .await
        .expect("cancelled within 200 ms");
    let error = result
        .expect("task joined")
        .expect_err("cancelled query must return an error");
    assert!(
        error.message().to_lowercase().contains("cancel"),
        "unexpected cancel error: {}",
        error.message()
    );
    let sets = connection
        .run("select 1", 10)
        .await
        .expect("connection remains usable after cancel");
    assert_eq!(sets.len(), 1);
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "cancel took {:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn row_cap_marks_truncated() {
    let Some(connection) = connection().await else {
        return;
    };
    let sets = connection
        .run("select generate_series(1, 5)", 3)
        .await
        .expect("query succeeds");
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].rows.len(), 3);
    assert!(sets[0].truncated);
}

#[tokio::test]
async fn cursor_streaming_reports_chunks_and_respects_cap() {
    let Some(connection) = connection().await else {
        return;
    };
    let mut chunks = Vec::new();
    let sets = connection
        .run_streaming("select generate_series(1, 5) as n", 3, 2, |chunk| {
            chunks.push((
                chunk.columns,
                chunk.rows.len(),
                chunk.row_count,
                chunk.truncated,
            ));
        })
        .await
        .expect("streaming query succeeds");
    assert_eq!(sets.len(), 1);
    assert_eq!(sets[0].columns, ["n"]);
    assert_eq!(sets[0].rows.len(), 3);
    assert!(sets[0].truncated);
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].0, ["n"]);
    assert_eq!(chunks[0].1, 2);
    assert_eq!(chunks[0].2, 2);
    assert!(!chunks[0].3);
    assert_eq!(chunks[1].1, 1);
    assert_eq!(chunks[1].2, 3);
    assert!(chunks[1].3);
}

#[tokio::test]
async fn cursor_query_inside_transaction_keeps_transaction() {
    let Some(connection) = connection().await else {
        return;
    };
    let _ = connection.run("begin", 10).await.expect("begin succeeds");
    assert_eq!(connection.transaction_status(), "InTransaction");
    let sets = connection
        .run("select generate_series(1, 2)", 10)
        .await
        .expect("select in transaction succeeds");
    assert_eq!(sets[0].rows.len(), 2);
    assert_eq!(connection.transaction_status(), "InTransaction");
    let _ = connection
        .run("rollback", 10)
        .await
        .expect("rollback succeeds");
    assert_eq!(connection.transaction_status(), "Idle");
}

#[tokio::test]
async fn cursor_declare_error_maps_position_and_recovers() {
    let Some(connection) = connection().await else {
        return;
    };
    let query = "select * from pgx_missing_table_for_cursor_test";
    let error = connection
        .run(query, 10)
        .await
        .expect_err("missing table must fail");
    assert!(error.message().contains("does not exist"), "{error:?}");
    let position = error.position().expect("mapped error position");
    assert!(position < query.len(), "position {position}");
    assert_eq!(connection.transaction_status(), "Idle");
    let sets = connection
        .run("select 1", 10)
        .await
        .expect("connection usable after declare error");
    assert_eq!(sets[0].rows.len(), 1);
}
