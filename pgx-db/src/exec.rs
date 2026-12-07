use crate::{
    catalog::CatalogNode,
    config::{ConnectionConfig, SslMode},
    error::DbError,
    meta::Vars,
    result::ResultSet,
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio_postgres::{CancelToken, NoTls, SimpleQueryMessage, error::ErrorPosition};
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
    Connected(String),
    Results {
        sets: Vec<ResultSet>,
        elapsed: std::time::Duration,
        txn: String,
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
        vars: Vars,
        error: Option<String>,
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
}

pub type DbEventSender = UnboundedSender<DbEvent>;
pub type DbEventReceiver = UnboundedReceiver<DbEvent>;

#[derive(Clone)]
pub struct DbConnection {
    pub(crate) client: Arc<tokio_postgres::Client>,
    cancel: CancelToken,
    connector: TlsConnector,
    txn: Arc<Mutex<String>>,
}

impl DbConnection {
    pub async fn connect(config: &ConnectionConfig) -> Result<Self, DbError> {
        let pg_config = config.to_tokio_config();
        let txn = Arc::new(Mutex::new("Idle".to_owned()));
        if config.sslmode == SslMode::Disable {
            let (client, connection) = pg_config.connect(NoTls).await?;
            let cancel = client.cancel_token();
            tokio::spawn(async move {
                let _ = connection.await;
            });
            return Ok(Self {
                client: Arc::new(client),
                cancel,
                connector: TlsConnector::Plain(NoTls),
                txn,
            });
        }

        let tls = make_rustls_connector(config)?;
        let (client, connection) = pg_config.connect(tls.clone()).await?;
        let cancel = client.cancel_token();
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(Self {
            client: Arc::new(client),
            cancel,
            connector: TlsConnector::Rustls(Arc::new(tls)),
            txn,
        })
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
        let verb = sql
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        match verb.as_str() {
            "begin" => self.set_txn("InTransaction"),
            "commit" | "rollback" => self.set_txn("Idle"),
            _ => {}
        }

        let messages = match self.client.simple_query(sql).await {
            Ok(messages) => messages,
            Err(error) => {
                if matches!(
                    self.transaction_status().as_str(),
                    "InTransaction" | "Failed"
                ) {
                    self.set_txn("Failed");
                }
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
                    set.command_tag = format!("{rows} rows");
                    sets.push(set);
                }
                SimpleQueryMessage::RowDescription(_) => {}
                _ => {}
            }
        }
        if let Some(set) = current {
            sets.push(set);
        }
        Ok(sets)
    }
}

fn make_rustls_connector(config: &ConnectionConfig) -> Result<MakeRustlsConnect, DbError> {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for cert in native.certs {
        let _ = roots.add(cert);
    }
    let client_config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let _ = config;
    Ok(MakeRustlsConnect::new(client_config))
}
