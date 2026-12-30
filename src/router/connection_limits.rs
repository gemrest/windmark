use std::{future::Future, io, num::NonZeroUsize, time::Duration};

/// These limits apply to each server when it starts.
///
/// Defaults preserve unlimited connections and stage durations. A zero drain
/// timeout cancels active connections immediately when shutdown is requested.
/// Cancellation drops unfinished handler futures; it cannot undo their effects
/// or interrupt synchronous code that blocks a runtime worker.
/// Stage timeouts and a non-zero drain timeout require Tokio's time driver.
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct ConnectionLimits {
  /// This cap includes connections waiting for their TLS handshake.
  pub max_connections:   Option<NonZeroUsize>,
  /// This deadline covers the complete TLS handshake.
  pub handshake_timeout: Option<Duration>,
  /// This deadline covers the complete request, including its CRLF terminator.
  pub request_timeout:   Option<Duration>,
  /// This deadline covers writing a response to the client.
  pub write_timeout:     Option<Duration>,
  /// This deadline covers sending the TLS close notification.
  pub shutdown_timeout:  Option<Duration>,
  /// Active connections may finish during this period after acceptance stops.
  pub drain_timeout:     Duration,
}

pub(super) async fn with_timeout<F: Future>(
  duration: Option<Duration>,
  future: F,
) -> io::Result<F::Output> {
  match duration {
    Some(duration) =>
      tokio::time::timeout(duration, future).await.map_err(|_| {
        io::Error::new(io::ErrorKind::TimedOut, "connection deadline elapsed")
      }),
    None => Ok(future.await),
  }
}
