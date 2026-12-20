//! Live checks for the schema browser. Gated on `PGX_TEST_URL`.
//!
//! Run with: `PGX_TEST_URL=postgres://... cargo test -p pgx-db --test catalog_live`

use pgx_db::{
    catalog::{CatalogNode, NodeKind},
    config::ConnectionConfig,
    exec::DbConnection,
    meta::{Vars, commands, parse},
};
use std::{env, sync::OnceLock, time::Duration};
use tokio::sync::Mutex as AsyncMutex;

async fn connection() -> Option<DbConnection> {
    let url = env::var("PGX_TEST_URL").ok()?;
    let config = ConnectionConfig::from_url(&url).expect("valid PGX_TEST_URL");
    Some(
        DbConnection::connect(&config)
            .await
            .expect("connect PGX_TEST_URL"),
    )
}

/// Cross-process advisory lock held until this test binary exits, so
/// catalog_live and meta_live never drop the shared fixture underneath
/// each other.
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

/// Apply the shared fixture once so the catalog assertions are independent of
/// whatever tables the target database happens to contain.
async fn setup_fixture() {
    static SETUP: OnceLock<AsyncMutex<()>> = OnceLock::new();
    static DONE: OnceLock<Result<(), String>> = OnceLock::new();
    let lock = SETUP.get_or_init(|| AsyncMutex::new(()));
    let _guard = lock.lock().await;
    if let Some(result) = DONE.get() {
        result.clone().expect("fixture setup");
        return;
    }
    let result = async {
        hold_fixture_lock().await?;
        let connection = connection().await.ok_or("no PGX_TEST_URL")?;
        for line in parse(include_str!("fixtures/schema.sql")) {
            if let commands::Outcome::Error(message) =
                commands::execute(Some(&connection), &line, None, &mut Vars::default()).await
            {
                return Err(message);
            }
        }
        Ok(())
    }
    .await;
    let _ = DONE.set(result.clone());
    result.expect("fixture setup");
}

#[tokio::test]
async fn load_catalog_returns_relations_and_columns() {
    let Some(connection) = connection().await else {
        return;
    };
    setup_fixture().await;
    let nodes = connection.load_catalog().await.expect("load catalog");
    assert!(nodes.iter().any(|node| node.kind == NodeKind::Schema));
    assert!(
        nodes
            .iter()
            .any(|node| node.kind == NodeKind::Table && node.id == "fixture.users"),
        "expected fixture.users in bulk catalog"
    );
    assert!(
        nodes
            .iter()
            .any(|node| node.kind == NodeKind::Column
                && node.parent.as_deref() == Some("fixture.users")),
        "expected columns of fixture.users in bulk catalog"
    );
}

#[tokio::test]
async fn lists_schemas_children_and_detail() {
    let Some(connection) = connection().await else {
        return;
    };

    let schemas = connection.list_schemas().await.expect("list schemas");
    assert!(!schemas.is_empty());
    assert!(schemas.iter().all(|node| node.kind == NodeKind::Schema));
    assert!(
        schemas
            .iter()
            .all(|node| !node.id.starts_with("pg_") && node.id != "information_schema"),
        "system schemas must be filtered"
    );

    let public = schemas
        .iter()
        .find(|node| node.label == "public")
        .unwrap_or(&schemas[0]);
    let children = connection
        .list_children(public)
        .await
        .expect("list schema children");
    assert!(
        children
            .iter()
            .all(|node| node.parent.as_deref() == Some(public.id.as_str())),
        "children must point at their parent"
    );

    // Exercise relation detail against a guaranteed-present relation.
    let pg_class = CatalogNode {
        id: "pg_catalog.pg_class".into(),
        parent: Some("pg_catalog".into()),
        kind: NodeKind::Table,
        label: "pg_class".into(),
        has_children: true,
    };
    let detail = connection.detail(&pg_class).await.expect("relation detail");
    assert!(detail.contains("Column"), "detail was:\n{detail}");
    assert!(detail.contains("Total size"), "detail was:\n{detail}");

    let relation_children = connection
        .list_children(&pg_class)
        .await
        .expect("relation children");
    assert!(
        relation_children
            .iter()
            .any(|node| node.kind == NodeKind::Column),
        "expected columns under pg_class"
    );
}

#[tokio::test]
#[ignore = "needs a `bench` schema with 5000 tables"]
async fn bench_schema_lists_five_thousand_tables_fast() {
    let Some(connection) = connection().await else {
        return;
    };
    let schemas = connection.list_schemas().await.expect("list schemas");
    let bench = schemas
        .iter()
        .find(|node| node.label == "bench")
        .expect("bench schema exists");

    let started = std::time::Instant::now();
    let children = connection
        .list_children(bench)
        .await
        .expect("list bench children");
    let elapsed = started.elapsed();

    let tables = children
        .iter()
        .filter(|node| node.kind == NodeKind::Table)
        .count();
    assert_eq!(tables, 5000, "expected 5000 tables, got {tables}");
    assert_eq!(
        children.len(),
        5000,
        "table row types must not duplicate tables"
    );
    let unique: std::collections::HashSet<&str> =
        children.iter().map(|node| node.id.as_str()).collect();
    assert_eq!(unique.len(), children.len(), "node ids must be unique");
    assert!(elapsed < Duration::from_secs(2), "listing took {elapsed:?}");

    let first = children
        .iter()
        .find(|node| node.kind == NodeKind::Table)
        .expect("a table exists");
    let detail = connection.detail(first).await.expect("table detail");
    assert!(detail.starts_with("Table bench."), "detail was:\n{detail}");
    assert!(detail.contains("Column"), "detail was:\n{detail}");
    assert!(detail.contains("Total size"), "detail was:\n{detail}");
}
