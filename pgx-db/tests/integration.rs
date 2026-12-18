use pgx_db::{config::ConnectionConfig, exec::DbConnection, splitter};
use std::{env, time::Duration};
use tokio::time::Instant;

async fn connection() -> Option<DbConnection> {
    let url = env::var("PGX_TEST_URL").ok()?;
    let config = ConnectionConfig::from_url(&url).ok()?;
    DbConnection::connect(&config).await.ok()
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
    let _ = result.expect("task joined");
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "cancel took {:?}",
        started.elapsed()
    );
}
