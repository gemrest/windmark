use super::{
  connection_limits::with_timeout,
  request_handler::RequestHandler,
  tls::TlsStream,
  Partials,
};
use log::{error, info};
use openssl::ssl::{Ssl, SslAcceptor};
use std::{
  error::Error,
  future::Future,
  io,
  net::SocketAddr,
  pin::Pin,
  sync::Arc,
};
use tokio::{
  io::AsyncWriteExt,
  net::{TcpListener, TcpStream},
  task::{JoinError, JoinSet},
};

type ConnectionResult = Result<(), Box<dyn Error + Send + Sync>>;

/// A server owns a bound listener and the configuration used to serve it.
///
/// Create a server with `Router::bind`. Running it consumes the server.
/// Dropping it releases the listener and cancels active connection tasks.
pub struct Server {
  pub(super) listener: TcpListener,
  pub(super) handler:  Arc<ConnectionHandler>,
}

pub(super) struct ConnectionHandler {
  pub(super) requests: RequestHandler,
  pub(super) partials: Partials,
  pub(super) acceptor: Arc<SslAcceptor>,
}

impl Server {
  /// Return the listener's local address, including its assigned port.
  ///
  /// # Errors
  ///
  /// This method returns an error if the operating system cannot retrieve
  /// the listener's address.
  pub fn local_addr(&self) -> io::Result<SocketAddr> {
    self.listener.local_addr()
  }

  /// Serve requests until an interrupt arrives, then drain connections for
  /// the configured period. If the interrupt handler cannot be installed,
  /// keep serving until the process terminates.
  pub async fn run(self) {
    self
      .run_until(async {
        if let Err(error) = tokio::signal::ctrl_c().await {
          error!("cannot listen for interrupts: {error}");
          std::future::pending::<()>().await;
        }
      })
      .await;
  }

  /// Serve requests until `shutdown` completes, then drain connections for
  /// the configured period and cancel any remaining handler futures.
  pub async fn run_until(self, shutdown: impl Future<Output = ()>) {
    let limits = self.handler.requests.connection_limits;
    let mut connections = JoinSet::new();

    tokio::pin!(shutdown);
    info!("windmark is listening for connections");

    loop {
      let can_accept = limits
        .max_connections
        .is_none_or(|maximum| connections.len() < maximum.get());

      tokio::select! {
        biased;

        () = &mut shutdown => break,
        Some(result) = connections.join_next() => report_connection(result),
        incoming = self.listener.accept(), if can_accept => match incoming {
          Ok((stream, _)) => {
            connections.spawn(serve_connection(self.handler.clone(), stream));
          }
          Err(error) => error!("TCP accept error: {error}"),
        },
      }
    }

    drop(self.listener);

    if limits.drain_timeout.is_zero() || connections.is_empty() {
      return;
    }

    let drain = async {
      while let Some(result) = connections.join_next().await {
        report_connection(result);
      }
    };

    // Dropping the join set cancels any tasks left after the deadline.
    let _ = tokio::time::timeout(limits.drain_timeout, drain).await;
  }
}

async fn serve_connection(
  handler: Arc<ConnectionHandler>,
  stream: TcpStream,
) -> ConnectionResult {
  let ssl = Ssl::new(handler.acceptor.context())?;
  let mut stream = TlsStream::new(ssl, stream)?;
  let limits = handler.requests.connection_limits;

  with_timeout(limits.handshake_timeout, Pin::new(&mut stream).accept())
    .await??;
  handler
    .requests
    .handle(&mut stream, &handler.partials)
    .await?;
  with_timeout(limits.shutdown_timeout, stream.shutdown()).await??;

  Ok(())
}

fn report_connection(result: Result<ConnectionResult, JoinError>) {
  match result {
    Ok(Ok(())) => {}
    Ok(Err(error)) => error!("connection error: {error}"),
    Err(error) if error.is_panic() => error!("connection task panicked"),
    Err(error) => error!("connection task failed: {error}"),
  }
}
