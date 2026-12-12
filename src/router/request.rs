use super::{connection_limits::with_timeout, tls::TlsStream};
use iri_string::types::UriAbsoluteStr;
use std::{
  io::{self, ErrorKind},
  time::Duration,
};
use tokio::io::AsyncReadExt;
use url::Url;

/// Gemini limits a request URI to 1024 bytes, excluding its CRLF terminator.
const MAX_REQUEST_URI_BYTES: usize = 1024;

pub async fn read_request(
  stream: &mut TlsStream,
  timeout: Option<Duration>,
) -> io::Result<Option<Url>> {
  with_timeout(timeout, async {
    let mut buffer = [0; MAX_REQUEST_URI_BYTES + 2];
    let mut length = 0;

    loop {
      let size = stream.read(&mut buffer[length..]).await?;

      if size == 0 {
        return Ok(None);
      }

      // A CR at the end of the previous read can start the terminator.
      let start = length.saturating_sub(1);

      length += size;

      if let Some(end) = buffer[start..length]
        .windows(2)
        .position(|pair| pair == b"\r\n")
      {
        let request = std::str::from_utf8(&buffer[..start + end])
          .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;

        return parse_uri(request)
          .map(Some)
          .map_err(|error| io::Error::new(ErrorKind::InvalidData, error));
      }

      let uri_length = length - usize::from(buffer[length - 1] == b'\r');

      if uri_length > MAX_REQUEST_URI_BYTES {
        return Err(io::Error::new(
          ErrorKind::InvalidData,
          format!("request URI exceeds {MAX_REQUEST_URI_BYTES} bytes"),
        ));
      }
    }
  })
  .await?
}

pub fn parse_uri(request: &str) -> Result<Url, String> {
  let mut url = Url::parse(request).map_err(|error| error.to_string())?;
  // Url normalises input, so validate the original request as well.
  let original = UriAbsoluteStr::new(request)
    .map_err(|_| "request URI contains invalid syntax")?;

  if original
    .authority_components()
    .is_some_and(|authority| authority.userinfo().is_some())
    || !url.username().is_empty()
    || url.password().is_some()
  {
    return Err("request URI must not contain userinfo".into());
  }

  if url.scheme() == "gemini" && url.host_str().is_none_or(str::is_empty) {
    return Err("Gemini request URI requires a host".into());
  }

  if url.path().is_empty() {
    url.set_path("/");
  }

  Ok(url)
}
