//! Read-only catalog dump: schemas, child counts and timing.
//!
//! Usage: `cargo run -p pgx-db --example catalog_dump -- postgres://...`

use pgx_db::{catalog::NodeKind, config::ConnectionConfig, exec::DbConnection};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::args()
        .nth(1)
        .or_else(|| std::env::var("PGX_TEST_URL").ok())
        .ok_or("usage: catalog_dump <postgres-url>")?;
    let config = ConnectionConfig::from_url(&url)?;
    let connection = DbConnection::connect(&config).await?;

    let databases = connection
        .run(
            "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY 1",
            100,
        )
        .await?;
    for set in databases {
        for row in set.rows {
            println!(
                "database: {}",
                row.first().and_then(|v| v.as_deref()).unwrap_or("")
            );
        }
    }

    let started = std::time::Instant::now();
    let schemas = connection.list_schemas().await?;
    println!("schemas: {} ({:?})", schemas.len(), started.elapsed());

    for schema in &schemas {
        let started = std::time::Instant::now();
        let children = connection.list_children(schema).await?;
        let tables = children
            .iter()
            .filter(|node| node.kind == NodeKind::Table)
            .count();
        let types = children
            .iter()
            .filter(|node| node.kind == NodeKind::Type)
            .count();
        let unique: std::collections::HashSet<&str> =
            children.iter().map(|node| node.id.as_str()).collect();
        println!(
            "  {:<24} {:>6} children, {:>6} tables, {:>6} types, {:>6} unique  {:?}",
            schema.label,
            children.len(),
            tables,
            types,
            unique.len(),
            started.elapsed()
        );
    }

    if let Some(bench) = schemas.iter().find(|schema| schema.label == "bench") {
        let started = std::time::Instant::now();
        let children = connection.list_children(bench).await?;
        println!(
            "bench: {} children in {:?}",
            children.len(),
            started.elapsed()
        );
    }

    Ok(())
}
