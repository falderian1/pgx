//! LISTEN / NOTIFY support.
//!
//! `LISTEN` only works outside a transaction and notifications arrive on
//! the connection that issued them, so the listener owns a dedicated
//! connection created from the same config.
//!
//! tokio-postgres delivers notifications as `AsyncMessage::Notification`
//! on the raw `Connection` future. `DbConnection` spawns that future and
//! discards async messages, so the listener reconnects with its own
//! connection/task pair and drives `poll_message` directly.

use crate::{config::ConnectionConfig, error::DbError};
use tokio::sync::mpsc;

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub channel: String,
    pub payload: String,
}

/// Spawn a listening connection for `channels`.
///
/// Returns the receiver for notifications and a join handle for the
/// listener task (the caller keeps it alive for the session).
pub async fn start(
    config: &ConnectionConfig,
    channels: &[String],
) -> Result<
    (
        mpsc::UnboundedReceiver<Notification>,
        tokio::task::JoinHandle<()>,
    ),
    DbError,
> {
    let pg_config = config.to_tokio_config();
    let connector = no_tls_connector(config);
    let listen_sql = channels
        .iter()
        .map(|channel| format!("LISTEN {}", quote_ident(channel)))
        .collect::<Vec<_>>()
        .join("; ");

    let (sender, receiver) = mpsc::unbounded_channel();
    let error_sender = sender.clone();
    let task = tokio::spawn(async move {
        use tokio_postgres::AsyncMessage;
        // Connecting and issuing LISTEN are network round trips: run them
        // off the UI task and report failures as a notification.
        let (client, mut connection) = match pg_config.connect(connector).await {
            Ok(pair) => pair,
            Err(error) => {
                let _ = error_sender.send(Notification {
                    channel: "listen error".into(),
                    payload: error.to_string(),
                });
                return;
            }
        };
        // The LISTEN query only makes progress while the connection future
        // is polled, so drive both together.
        let listen = client.simple_query(&listen_sql);
        tokio::pin!(listen);
        loop {
            tokio::select! {
                result = &mut listen => {
                    if let Err(error) = result {
                        let _ = sender.send(Notification {
                            channel: "listen error".into(),
                            payload: error.to_string(),
                        });
                        return;
                    }
                    break;
                }
                _ = futures_util::future::poll_fn(|cx| {
                    std::pin::Pin::new(&mut connection).poll_message(cx)
                }) => {}
            }
        }

        // poll_message is the documented way to observe async messages;
        // wrap it in a future and keep polling with a timeout so the task
        // stays responsive to cancellation.
        loop {
            let message = tokio::time::timeout(std::time::Duration::from_millis(250), async {
                futures_util::future::poll_fn(|cx| {
                    std::pin::Pin::new(&mut connection).poll_message(cx)
                })
                .await
            })
            .await;
            match message {
                Err(_) => continue, // timeout: keep polling
                Ok(Some(Ok(AsyncMessage::Notification(notification)))) => {
                    let _ = sender.send(Notification {
                        channel: notification.channel().to_owned(),
                        payload: notification.payload().to_owned(),
                    });
                }
                Ok(Some(Ok(_))) => {}
                Ok(Some(Err(_))) | Ok(None) => break,
            }
        }
    });
    Ok((receiver, task))
}

fn no_tls_connector(config: &ConnectionConfig) -> tokio_postgres::NoTls {
    let _ = config;
    tokio_postgres::NoTls
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::quote_ident;

    #[test]
    fn quote_ident_doubles_quotes() {
        assert_eq!(quote_ident("jobs"), "\"jobs\"");
        assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
    }
}
