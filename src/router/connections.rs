use super::request_handler::RequestHandler;
use crate::runtime::{self, with_timeout, TcpListener, TcpStream, TlsStream};
use futures_util::{
  future::{AbortHandle, Abortable, BoxFuture},
  stream::FuturesUnordered,
  FutureExt,
  StreamExt,
};
use log::error;
use openssl::ssl::{Ssl, SslAcceptor};
use std::{
  future::Future,
  panic::AssertUnwindSafe,
  pin::Pin,
  sync::Arc,
  task::{Context, Poll},
};

struct ConnectionTask {
  completion: BoxFuture<'static, ()>,
  abort:      AbortHandle,
}

impl Future for ConnectionTask {
  type Output = ();

  fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
    self.completion.as_mut().poll(context)
  }
}

impl Drop for ConnectionTask {
  fn drop(&mut self) { self.abort.abort(); }
}

fn spawn_connection(
  handler: Arc<RequestHandler>,
  acceptor: Arc<SslAcceptor>,
  stream: TcpStream,
) -> ConnectionTask {
  let (abort, registration) = AbortHandle::new_pair();
  let served_connection = async move {
    let ssl = Ssl::new(acceptor.context())?;
    let mut stream = TlsStream::new(ssl, stream)?;
    let limits = handler.connection_limits;

    with_timeout(limits.handshake_timeout, Pin::new(&mut stream).accept())
      .await??;

    if let Err(error) = handler.handle(&mut stream).await {
      error!("request handling error: {error}");

      // An incomplete write must not look like a completed response to clients.
      return Ok(());
    }

    with_timeout(limits.shutdown_timeout, runtime::shutdown(&mut stream))
      .await??;

    Ok::<(), runtime::TaskError>(())
  };
  let reported_connection = async move {
    match AssertUnwindSafe(served_connection).catch_unwind().await {
      Ok(Ok(())) => {}
      Ok(Err(error)) => error!("connection error: {error}"),
      Err(_) => error!("connection task panicked"),
    }
  };
  let abortable_connection = async move {
    // An abort is the requested cancellation, so it needs no report.
    let _ = Abortable::new(reported_connection, registration).await;
  };
  let task = runtime::spawn(abortable_connection);
  let completion = async move {
    if let Err(error) = task.await {
      error!("connection task failed: {error}");
    }
  }
  .boxed();

  ConnectionTask {
    completion,
    abort,
  }
}

pub(super) async fn serve(
  listener: TcpListener,
  handler: Arc<RequestHandler>,
  acceptor: Arc<SslAcceptor>,
  shutdown: impl Future<Output = ()>,
) {
  let limits = handler.connection_limits;
  let mut connections = FuturesUnordered::new();
  let shutdown = shutdown.fuse();

  futures_util::pin_mut!(shutdown);

  loop {
    let can_accept = limits
      .max_connections
      .is_none_or(|maximum| connections.len() < maximum.get());
    let event = {
      let incoming = async {
        if !can_accept {
          std::future::pending::<()>().await;
        }

        listener.accept().await
      }
      .fuse();
      let completed = async {
        if connections.is_empty() {
          std::future::pending::<()>().await;
        }

        connections.next().await;
      }
      .fuse();

      futures_util::pin_mut!(incoming, completed);

      futures_util::select_biased! {
        () = shutdown => break,
        () = completed => None,
        connection = incoming => Some(connection),
      }
    };

    if let Some(connection) = event {
      match connection {
        Ok((stream, _)) =>
          connections.push(spawn_connection(
            handler.clone(),
            acceptor.clone(),
            stream,
          )),
        Err(error) => error!("TCP accept error: {error}"),
      }
    }
  }

  drop(listener);

  let drain = async { while connections.next().await.is_some() {} };

  // An elapsed drain is expected: dropping `connections` cancels the rest.
  let _ = with_timeout(Some(limits.drain_timeout), drain).await;
}
