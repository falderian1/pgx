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
    #[error("{0}")]
    Message(String),
}

impl DbError {
    /// Build a plain-text error.
    pub fn msg(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }

    /// Character offset reported by Postgres, if any.
    pub fn position(&self) -> Option<usize> {
        match self {
            DbError::Query(_, position) => *position,
            _ => None,
        }
    }

    /// Best-effort human-readable text, including server DB error details.
    pub fn message(&self) -> String {
        match self {
            DbError::Query(error, _) | DbError::Connect(error) => {
                // tokio_postgres::Error's Display is just "db error"; the
                // server's text lives in the DB error.
                match error.as_db_error() {
                    Some(db) => db.message().to_owned(),
                    None => error.to_string(),
                }
            }
            DbError::Message(message) => message.clone(),
            other => other.to_string(),
        }
    }
}
