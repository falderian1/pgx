use thiserror::Error;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("invalid connection string")]
    InvalidConnection,
    #[error("unsupported sslmode: {0}")]
    UnsupportedSslMode(String),
    #[error("connection failed: {0}")]
    Connect(#[from] tokio_postgres::Error),
    #[error("query failed: {0}")]
    Query(#[source] tokio_postgres::Error, Option<usize>),
    #[error("task failed: {0}")]
    Join(#[from] tokio::task::JoinError),
}

impl DbError {
    /// Character offset reported by Postgres, if any.
    pub fn position(&self) -> Option<usize> {
        match self {
            DbError::Query(_, position) => *position,
            _ => None,
        }
    }

    pub fn message(&self) -> String {
        match self {
            DbError::Query(error, _) => error.to_string(),
            other => other.to_string(),
        }
    }
}
