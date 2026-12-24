//! Streaming export: `COPY (query) TO STDOUT` written straight to disk in
//! constant memory, plus client-side `\copy` (CSV in) for tier 2.
//!
//! The streaming path never materialises rows: `copy_out` yields chunks
//! that go to the file writer immediately.

use crate::{error::DbError, exec::DbConnection};
use futures_util::SinkExt;
use std::{
    fs::File,
    io::{BufWriter, Read, Write},
    path::Path,
};
use tokio_postgres::{CopyInSink, CopyOutStream};

/// Stream `COPY (query) TO STDOUT` in CSV or TSV with a header row.
pub async fn copy_query_to_file(
    connection: &DbConnection,
    query: &str,
    path: &Path,
    format: crate::export::Format,
) -> Result<u64, DbError> {
    let options = match format {
        crate::export::Format::Tsv => "FORMAT csv, HEADER true, DELIMITER E'\\t'",
        _ => "FORMAT csv, HEADER true",
    };
    let wrapped = wrap_copy_query(query, options);
    copy_out_to_file(connection, &wrapped, path).await
}

/// Stream raw `COPY ... TO STDOUT` text into `path`.
pub async fn copy_out_to_file(
    connection: &DbConnection,
    copy_sql: &str,
    path: &Path,
) -> Result<u64, DbError> {
    let mut stream = std::pin::pin!(
        connection
            .copy_out_stream(copy_sql)
            .await
            .map_err(|error| DbError::msg(error.to_string()))?
    );
    let file = File::create(path)
        .map_err(|error| DbError::msg(format!("cannot create {}: {error}", path.display())))?;
    let mut writer = BufWriter::new(file);
    let mut chunks = 0u64;
    use futures_util::StreamExt;
    while let Some(result) = stream.as_mut().next().await {
        let chunk = result.map_err(|error| DbError::msg(error.to_string()))?;
        writer
            .write_all(&chunk)
            .map_err(|error| DbError::msg(format!("write failed: {error}")))?;
        chunks += 1;
    }
    writer
        .flush()
        .map_err(|error| DbError::msg(format!("flush failed: {error}")))?;
    Ok(chunks)
}

/// Stream `COPY table FROM STDIN WITH (FORMAT csv)` from `path`.
///
/// Client-side `\copy`: the file is fed in chunks; the server streams it.
pub async fn copy_csv_from_file(
    connection: &DbConnection,
    table: &str,
    path: &Path,
) -> Result<u64, DbError> {
    copy_from_file(connection, table, path, crate::export::Format::Csv, &[]).await
}

/// Client-side `\copy` import for CSV/TSV files with optional column mapping.
pub async fn copy_from_file(
    connection: &DbConnection,
    table: &str,
    path: &Path,
    format: crate::export::Format,
    columns: &[String],
) -> Result<u64, DbError> {
    let file = File::open(path)
        .map_err(|error| DbError::msg(format!("cannot read {}: {error}", path.display())))?;
    let mut reader = std::io::BufReader::new(file);
    let delimiter = match format {
        crate::export::Format::Tsv => "E'\\t'",
        _ => "','",
    };
    let column_list = if columns.is_empty() {
        String::new()
    } else {
        format!(" ({})", columns.join(", "))
    };
    let copy_sql = if column_list.is_empty() {
        format!("COPY {table} FROM STDIN WITH (FORMAT csv, HEADER true, DELIMITER {delimiter})")
    } else {
        format!(
            "COPY {table}{column_list} FROM STDIN WITH (FORMAT csv, HEADER true, DELIMITER {delimiter})"
        )
    };
    let mut sink = std::pin::pin!(
        connection
            .copy_in_sink(&copy_sql)
            .await
            .map_err(|error| DbError::msg(error.to_string()))?
    );
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = reader
            .read(&mut buf)
            .map_err(|error| DbError::msg(format!("read failed: {error}")))?;
        if read == 0 {
            break;
        }
        sink.as_mut()
            .send(bytes::Bytes::copy_from_slice(&buf[..read]))
            .await
            .map_err(|error| DbError::msg(error.to_string()))?;
        total += read as u64;
    }
    sink.as_mut()
        .finish()
        .await
        .map_err(|error| DbError::msg(error.to_string()))?;
    Ok(total)
}

impl DbConnection {
    /// Expose `copy_out` for the streaming helpers.
    pub async fn copy_out_stream(&self, sql: &str) -> Result<CopyOutStream, tokio_postgres::Error> {
        self.client.copy_out(sql).await
    }

    /// Expose `copy_in` for the streaming helpers.
    pub async fn copy_in_sink(
        &self,
        sql: &str,
    ) -> Result<CopyInSink<bytes::Bytes>, tokio_postgres::Error> {
        let sink = self.client.copy_in(sql).await?;
        Ok(sink)
    }
}

fn wrap_copy_query(query: &str, options: &str) -> String {
    let query = crate::splitter::split(query)
        .into_iter()
        .next()
        .map(|statement| statement.sql)
        .unwrap_or_else(|| query.to_owned());
    let query = query.trim().trim_end_matches(';').trim_end();
    format!("COPY ({query}) TO STDOUT WITH ({options})")
}

#[cfg(test)]
mod tests {
    use super::wrap_copy_query;

    #[test]
    fn copy_wrap_strips_trailing_semicolon_and_comments() {
        let query = wrap_copy_query("select 1; -- trailing note", "FORMAT csv");
        assert_eq!(query, "COPY (select 1) TO STDOUT WITH (FORMAT csv)");
        let query = wrap_copy_query("select ';' as semi;", "FORMAT csv");
        assert_eq!(
            query,
            "COPY (select ';' as semi) TO STDOUT WITH (FORMAT csv)"
        );
    }

    // Streaming paths need a live database; the live test file covers them.
}
