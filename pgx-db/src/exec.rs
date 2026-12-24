use crate::{
    catalog::CatalogNode,
    config::{ConnectionConfig, SslMode},
    error::DbError,
    meta::Vars,
    result::ResultSet,
};
use std::{
    path::PathBuf,
    pin::Pin,
    sync::{Arc, Mutex},
    task::Poll,
    time::Instant,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_postgres::{AsyncMessage, CancelToken, NoTls, SimpleQueryMessage, error::ErrorPosition};
use tokio_postgres_rustls::MakeRustlsConnect;

#[derive(Clone)]
pub enum TlsConnector {
    Plain(NoTls),
    Rustls(Arc<MakeRustlsConnect>),
}

impl TlsConnector {
    async fn cancel(&self, token: &CancelToken) {
        match self {
            TlsConnector::Plain(tls) => {
                let _ = token.cancel_query(*tls).await;
            }
            TlsConnector::Rustls(tls) => {
                let _ = token.cancel_query(tls.as_ref().clone()).await;
            }
        }
    }
}

#[derive(Debug, Clone)]
pub enum DbEvent {
    Connected {
        /// Masked connection string for display.
        label: String,
        /// Stable host/user/port/db/sslmode identity for history scoping.
        identity: String,
    },
    Results {
        sets: Vec<ResultSet>,
        elapsed: std::time::Duration,
        txn: String,
        /// Resolved SQL that produced these sets (for `\g` / full COPY export).
        sql: Option<String>,
    },
    Error {
        message: String,
        position: Option<usize>,
        buffer_start: usize,
        txn: String,
    },
    Cancelled,
    Disconnected,
    CatalogSchemas(Vec<CatalogNode>),
    /// Full catalog loaded in background for autocomplete.
    CatalogLoaded(Vec<CatalogNode>),
    CatalogChildren {
        parent_id: String,
        nodes: Vec<CatalogNode>,
    },
    CatalogDetail {
        id: String,
        text: String,
    },
    /// Batch of meta commands finished; carries the updated variables and the
    /// last client-side error, if any.
    BatchDone {
        sets: Vec<ResultSet>,
        elapsed: std::time::Duration,
        txn: String,
        vars: Box<Vars>,
        error: Option<String>,
        /// SQL that ran during this batch (updates `last_sql` and source).
        last_sql: Option<String>,
        cancelled: bool,
        /// Active `\o` redirection target after this batch.
        output_file: Option<PathBuf>,
    },
    /// Intermediate `\watch` iteration that updates results while staying
    /// in the running state.
    WatchUpdate {
        sets: Vec<ResultSet>,
        elapsed: std::time::Duration,
        txn: String,
    },
    /// Full-result COPY export finished in a background task.
    ExportDone {
        ok: bool,
        message: String,
    },
    /// Client-side copy wizard/import/export finished in a background task.
    CopyDone {
        ok: bool,
        message: String,
    },
    /// Non-mutating connection test finished in a background task.
    ConnTestResult {
        name: String,
        ok: bool,
        message: String,
    },
    /// Schema diff view result from two background connections.
    SchemaDiff {
        ok: bool,
        text: String,
    },
    /// `\e`: hand the current editor buffer to `$EDITOR`.
    EditRequest {
        text: String,
    },
    /// `\x`: toggle expanded output, or set it explicitly.
    SetExpanded(Option<bool>),
    /// `\q` in a meta batch.
    Quit,
    /// `\c`: reconnect with this connection string.
    ReconnectRequest(String),
    /// A LISTEN/NOTIFY delivery.
    Notify {
        channel: String,
        payload: String,
    },
    /// A server NOTICE/WARNING delivered on the main connection.
    Notice {
        severity: String,
        message: String,
    },
    /// Schema map tables/columns/foreign-key graph loaded in background.
    SchemaGraph(Box<crate::schema_graph::SchemaGraph>),
}

#[derive(Debug, Clone)]
pub struct DbNotice {
    pub severity: String,
    pub message: String,
}

/// Drive the connection future while forwarding server notices instead of
/// dropping them, matching `tokio_postgres::Connection::poll_message`.
async fn drive_connection<S, T>(
    mut connection: tokio_postgres::Connection<S, T>,
    notices: tokio::sync::mpsc::UnboundedSender<DbNotice>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    std::future::poll_fn(|cx| {
        loop {
            match Pin::new(&mut connection).poll_message(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Some(Ok(AsyncMessage::Notice(notice)))) => {
                    let _ = notices.send(DbNotice {
                        severity: notice.severity().to_owned(),
                        message: notice.message().to_owned(),
                    });
                }
                Poll::Ready(Some(Ok(_))) => {}
                Poll::Ready(Some(Err(_))) | Poll::Ready(None) => return Poll::Ready(()),
            }
        }
    })
    .await;
}

#[derive(Clone)]
pub struct DbConnection {
    pub(crate) client: Arc<tokio_postgres::Client>,
    cancel: CancelToken,
    connector: TlsConnector,
    txn: Arc<Mutex<String>>,
    notices: Arc<Mutex<tokio::sync::mpsc::UnboundedReceiver<DbNotice>>>,
}

impl DbConnection {
    pub async fn connect(config: &ConnectionConfig) -> Result<Self, DbError> {
        let pg_config = config.to_tokio_config();
        let txn = Arc::new(Mutex::new("Idle".to_owned()));
        let (notice_tx, notice_rx) = tokio::sync::mpsc::unbounded_channel();
        let notices = Arc::new(Mutex::new(notice_rx));
        if config.sslmode == SslMode::Disable {
            let (client, connection) = pg_config.connect(NoTls).await?;
            let cancel = client.cancel_token();
            tokio::spawn(drive_connection(connection, notice_tx));
            return Ok(Self {
                client: Arc::new(client),
                cancel,
                connector: TlsConnector::Plain(NoTls),
                txn,
                notices,
            });
        }

        let tls = make_rustls_connector(config)?;
        let (client, connection) = pg_config.connect(tls.clone()).await?;
        let cancel = client.cancel_token();
        tokio::spawn(drive_connection(connection, notice_tx));
        Ok(Self {
            client: Arc::new(client),
            cancel,
            connector: TlsConnector::Rustls(Arc::new(tls)),
            txn,
            notices,
        })
    }

    /// Drain server notices accumulated by the connection driver.
    pub fn drain_notices(&self) -> Vec<DbNotice> {
        let mut out = Vec::new();
        if let Ok(mut receiver) = self.notices.lock() {
            while let Ok(notice) = receiver.try_recv() {
                out.push(notice);
            }
        }
        out
    }

    /// Enforce read-only mode on the server session.
    ///
    /// Returns false when the server refuses the setting.
    pub async fn set_read_only(&self) -> Result<(), DbError> {
        self.client
            .simple_query("SET default_transaction_read_only = on")
            .await?;
        Ok(())
    }

    pub fn cancel(&self) {
        let token = self.cancel.clone();
        let connector = self.connector.clone();
        tokio::spawn(async move { connector.cancel(&token).await });
    }

    fn set_txn(&self, status: &str) {
        if let Ok(mut guard) = self.txn.lock() {
            *guard = status.to_owned();
        }
    }

    pub fn transaction_status(&self) -> String {
        self.txn
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_else(|_| "Unknown".to_owned())
    }

    pub async fn run(&self, sql: &str, cap: usize) -> Result<Vec<ResultSet>, DbError> {
        let started = Instant::now();
        let messages = match self.client.simple_query(sql).await {
            Ok(messages) => messages,
            Err(error) => {
                let current = self.transaction_status();
                let next = txn_after(&current, sql);
                self.set_txn(if next == "InTransaction" {
                    "Failed"
                } else {
                    &next
                });
                let position =
                    error
                        .as_db_error()
                        .and_then(|db| db.position())
                        .and_then(|position| match position {
                            ErrorPosition::Original(offset) => {
                                Some(offset.saturating_sub(1) as usize)
                            }
                            ErrorPosition::Internal { .. } => None,
                        });
                return Err(DbError::Query(error, position));
            }
        };
        let elapsed = started.elapsed();
        self.set_txn(&txn_after(&self.transaction_status(), sql));

        let statements = crate::splitter::split(sql);
        let mut statement_index = 0usize;
        let mut sets = Vec::new();
        let mut current: Option<ResultSet> = None;
        for message in messages {
            match message {
                SimpleQueryMessage::Row(row) => {
                    let set = current.get_or_insert_with(|| ResultSet::new(String::new(), elapsed));
                    if set.columns.is_empty() {
                        set.columns = row
                            .columns()
                            .iter()
                            .map(|column| column.name().to_owned())
                            .collect();
                    }
                    if set.rows.len() < cap {
                        set.rows.push(
                            (0..row.len())
                                .map(|index| row.get(index).map(str::to_owned))
                                .collect(),
                        );
                    } else {
                        set.truncated = true;
                    }
                }
                SimpleQueryMessage::CommandComplete(rows) => {
                    let mut set = current
                        .take()
                        .unwrap_or_else(|| ResultSet::new(String::new(), elapsed));
                    let statement = statements
                        .get(statement_index)
                        .map(|statement| statement.sql.as_str())
                        .unwrap_or(sql);
                    statement_index += 1;
                    let verb = leading_verb(statement);
                    set.command_tag =
                        command_tag_for(verb.as_deref(), rows, !set.columns.is_empty());
                    sets.push(set);
                }
                SimpleQueryMessage::RowDescription(columns) => {
                    let set = current.get_or_insert_with(|| ResultSet::new(String::new(), elapsed));
                    if set.columns.is_empty() {
                        set.columns = columns
                            .iter()
                            .map(|column| column.name().to_owned())
                            .collect();
                    }
                }
                _ => {}
            }
        }
        if let Some(set) = current {
            sets.push(set);
        }
        Ok(sets)
    }
}

/// Apply transaction-control statements in `sql` to `current`.
/// Light scan over the splitter; ignores leading SQL comments.
fn txn_after(current: &str, sql: &str) -> String {
    let mut state = current.to_owned();
    for statement in crate::splitter::split(sql) {
        let text = strip_leading_comments(&statement.sql);
        let mut words = text.split_whitespace().map(|word| {
            word.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '_')
                .to_ascii_lowercase()
        });
        let first = words.next().unwrap_or_default();
        let second = words.next().unwrap_or_default();
        match first.as_str() {
            "begin" => state = "InTransaction".into(),
            "start" if second == "transaction" => state = "InTransaction".into(),
            "commit" | "end" | "abort" | "rollback" => {
                if first == "rollback" && second == "to" {
                    if state == "Failed" {
                        state = "InTransaction".into();
                    }
                } else {
                    state = "Idle".into();
                }
            }
            _ => {}
        }
    }
    state
}

fn leading_verb(sql: &str) -> Option<String> {
    let text = strip_leading_comments(sql);
    let word = text.split_whitespace().next()?;
    let word = word.trim_matches(|ch: char| !ch.is_ascii_alphabetic());
    if word.is_empty() {
        None
    } else {
        Some(word.to_ascii_uppercase())
    }
}

/// Build a psql-like tag from the statement verb and affected row count.
/// `simple_query` only exposes the row count, not the server's tag text.
fn command_tag_for(verb: Option<&str>, rows: u64, has_columns: bool) -> String {
    let verb = verb.unwrap_or("");
    if has_columns {
        return format!("{rows} rows");
    }
    match verb {
        "INSERT" => format!("INSERT 0 {rows}"),
        "UPDATE" | "DELETE" | "MERGE" => format!("{verb} {rows}"),
        "SELECT" | "VALUES" | "TABLE" | "WITH" | "" => format!("{rows} rows"),
        other => other.to_owned(),
    }
}

fn strip_leading_comments(text: &str) -> &str {
    let mut rest = text.trim_start();
    loop {
        if let Some(after) = rest.strip_prefix("--") {
            rest = after
                .split_once('\n')
                .map(|(_, tail)| tail.trim_start())
                .unwrap_or("");
        } else if let Some(after) = rest.strip_prefix("/*") {
            match after.split_once("*/") {
                Some((_, tail)) => rest = tail.trim_start(),
                None => return "",
            }
        } else {
            return rest;
        }
    }
}

pub(crate) fn make_rustls_connector(
    config: &ConnectionConfig,
) -> Result<MakeRustlsConnect, DbError> {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for cert in native.certs {
        let _ = roots.add(cert);
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|error| DbError::msg(format!("TLS setup failed: {error}")))?;
    let client_config = match config.sslmode {
        SslMode::Require => builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAnyServerCert { provider }))
            .with_no_client_auth(),
        _ => builder.with_root_certificates(roots).with_no_client_auth(),
    };
    Ok(MakeRustlsConnect::new(client_config))
}

/// `sslmode=require` matches libpq: encrypt the session without validating
/// the server certificate (use `verify-full` for CA + hostname checks).
#[derive(Debug)]
struct AcceptAnyServerCert {
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::client::danger::ServerCertVerifier for AcceptAnyServerCert {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txn_after_tracks_control_statements() {
        assert_eq!(txn_after("Idle", "begin"), "InTransaction");
        assert_eq!(
            txn_after("Idle", "  -- note\n start transaction;"),
            "InTransaction"
        );
        assert_eq!(txn_after("InTransaction", "commit"), "Idle");
        assert_eq!(txn_after("InTransaction", "END"), "Idle");
        assert_eq!(txn_after("InTransaction", "rollback"), "Idle");
        assert_eq!(
            txn_after("Failed", "rollback to savepoint x"),
            "InTransaction"
        );
        assert_eq!(
            txn_after("Idle", "/* c */ begin; select 1;"),
            "InTransaction"
        );
        assert_eq!(txn_after("InTransaction", "begin; commit;"), "Idle");
        assert_eq!(txn_after("InTransaction", "select 1"), "InTransaction");
        assert_eq!(txn_after("Idle", "select 'begin'"), "Idle");
    }

    #[test]
    fn command_tags_cover_dml_and_ddl() {
        assert_eq!(command_tag_for(Some("UPDATE"), 3, false), "UPDATE 3");
        assert_eq!(command_tag_for(Some("DELETE"), 0, false), "DELETE 0");
        assert_eq!(command_tag_for(Some("INSERT"), 2, false), "INSERT 0 2");
        assert_eq!(command_tag_for(Some("CREATE"), 0, false), "CREATE");
        assert_eq!(command_tag_for(Some("SELECT"), 3, true), "3 rows");
        assert_eq!(command_tag_for(Some("UPDATE"), 3, true), "3 rows");
        assert_eq!(
            leading_verb("  -- note\n update t set a = 1").as_deref(),
            Some("UPDATE")
        );
        assert_eq!(
            leading_verb("/* c */ delete from t").as_deref(),
            Some("DELETE")
        );
        assert_eq!(leading_verb("   "), None);
    }
}
