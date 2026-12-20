use tokio_postgres::NoTls;

#[tokio::test]
async fn postgres_is_reachable_when_requested() -> Result<(), Box<dyn std::error::Error>> {
    let Ok(url) = std::env::var("PGX_TEST_URL") else {
        return Ok(());
    };

    let (client, connection) = tokio_postgres::connect(&url, NoTls).await?;
    tokio::spawn(async move {
        let _ = connection.await;
    });

    let row = client.query_one("SELECT 1", &[]).await?;
    let value: i32 = row.get(0);
    assert_eq!(value, 1);

    Ok(())
}
