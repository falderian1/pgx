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

/// Suggest a likely fix for a common PostgreSQL error message.
pub fn suggestion(message: &str) -> Option<String> {
    let lower = message.to_ascii_lowercase();
    let hint = if lower.contains("password authentication failed")
        || lower.contains("fe_sendauth")
        || lower.contains("no password supplied")
    {
        "check the password, ~/.pgpass, PGPASSWORD, or the saved connection entry"
    } else if lower.contains("no pg_hba.conf entry")
        || lower.contains("ssl")
        || lower.contains("server does not support ssl")
    {
        "check sslmode (disable/prefer/require/verify-full) and server SSL settings"
    } else if lower.contains("does not exist") && lower.contains("database") {
        "check the database name or create it first (CREATE DATABASE ...)"
    } else if lower.contains("does not exist")
        && (lower.contains("relation") || lower.contains("table"))
    {
        "check schema/search_path, table name quoting, or refresh the schema (r)"
    } else if lower.contains("does not exist") && lower.contains("column") {
        "check the column name/alias and refresh the schema (r)"
    } else if lower.contains("syntax error") {
        "check SQL around the caret: quotes, commas, and missing keywords"
    } else if lower.contains("connection refused") || lower.contains("could not connect") {
        "verify host/port and that PostgreSQL is running"
    } else if lower.contains("timeout") || lower.contains("timed out") {
        "server may be slow or unreachable; cancel with Ctrl-c or check network"
    } else if lower.contains("duplicate key") || lower.contains("unique constraint") {
        "a row with that key already exists; use ON CONFLICT or another key"
    } else {
        return None;
    };
    Some(hint.to_owned())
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

    /// True when the error indicates the server connection is gone or closed.
    pub fn is_connection_lost(&self) -> bool {
        match self {
            DbError::Connect(_) => true,
            DbError::Query(error, _) => {
                error.is_closed()
                    || error
                        .as_db_error()
                        .is_some_and(|db| db.code().code().starts_with("08"))
            }
            _ => false,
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

#[cfg(test)]
mod tests {
    use super::suggestion;

    #[test]
    fn suggestions_cover_common_errors() {
        assert!(suggestion("password authentication failed for user \"x\"").is_some());
        assert!(suggestion("database \"app\" does not exist").is_some());
        assert!(suggestion("relation \"users\" does not exist").is_some());
        assert!(suggestion("syntax error at or near \"FROM\"").is_some());
        assert!(suggestion("could not connect to server: Connection refused").is_some());
        assert!(suggestion("no pg_hba.conf entry for host").is_some());
        assert!(suggestion("weird internal error").is_none());
    }
}
