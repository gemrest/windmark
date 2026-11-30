#[cfg(feature = "async-std")]
pub use async_std::main;
#[cfg(feature = "async-std")]
pub use async_std::{
  io::{ReadExt as AsyncReadExt, WriteExt as AsyncWriteExt},
  net::{TcpListener, TcpStream},
  sync::{Mutex as AsyncMutex, RwLock as AsyncRwLock},
};
use std::{future::Future, io, time::Duration};
#[cfg(feature = "tokio")]
pub use tokio::main;
#[cfg(feature = "tokio")]
pub use tokio::{
  io::{AsyncReadExt, AsyncWriteExt},
  net::{TcpListener, TcpStream},
  sync::{Mutex as AsyncMutex, RwLock as AsyncRwLock},
};

#[cfg(feature = "tokio")]
pub type TlsStream = tokio_openssl::SslStream<TcpStream>;
#[cfg(feature = "async-std")]
pub type TlsStream = async_std_openssl::SslStream<TcpStream>;

pub type TaskError = Box<dyn std::error::Error + Send + Sync>;

pub async fn with_timeout<F: Future>(
  duration: Option<Duration>,
  future: F,
) -> io::Result<F::Output> {
  let Some(duration) = duration else {
    return Ok(future.await);
  };
  #[cfg(feature = "tokio")]
  let result = tokio::time::timeout(duration, future).await;
  #[cfg(feature = "async-std")]
  let result = async_std::future::timeout(duration, future).await;

  result.map_err(|_| {
    io::Error::new(io::ErrorKind::TimedOut, "connection deadline elapsed")
  })
}

/// Dropping the returned future detaches the task rather than cancelling it.
pub fn spawn(
  task: impl Future<Output = ()> + Send + 'static,
) -> impl Future<Output = Result<(), TaskError>> + Send + 'static {
  #[cfg(feature = "tokio")]
  let joined = {
    let handle = tokio::spawn(task);

    async move { handle.await.map_err(TaskError::from) }
  };
  #[cfg(feature = "async-std")]
  let joined = {
    let handle = async_std::task::spawn(task);

    async move {
      handle.await;

      Ok(())
    }
  };

  joined
}

pub async fn shutdown(stream: &mut TlsStream) -> io::Result<()> {
  #[cfg(feature = "tokio")]
  let result = AsyncWriteExt::shutdown(stream).await;
  #[cfg(feature = "async-std")]
  let result = std::future::poll_fn(|context| {
    async_std::io::Write::poll_close(std::pin::Pin::new(&mut *stream), context)
  })
  .await;

  result
}

/// Complete when the process receives an interrupt under Tokio. The
/// async-std runtime has no signal support, so the future never completes;
/// neither does it under Tokio when the interrupt handler cannot be
/// installed.
pub async fn interrupt() {
  #[cfg(feature = "tokio")]
  match tokio::signal::ctrl_c().await {
    Ok(()) => return,
    Err(error) =>
      log::error!(
        "cannot listen for interrupts, so the server runs until the process \
         terminates: {error}"
      ),
  }

  std::future::pending::<()>().await;
}
