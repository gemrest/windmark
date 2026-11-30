use super::uri::valid_uri_characters;
use crate::runtime::{with_timeout, AsyncReadExt, TlsStream};
use std::{
  io::{self, ErrorKind},
  time::Duration,
};
use url::Url;

/// Gemini limits a request URI to 1024 bytes, excluding its CRLF terminator.
pub const MAX_REQUEST_URI_BYTES: usize = 1024;

/// Read and parse one request line within `timeout`. Return `None` when the
/// client closes the connection before sending a complete line.
///
/// # Errors
///
/// Malformed or oversized requests fail with `InvalidData`; elapsed deadlines
/// fail with `TimedOut`.
pub async fn read_request(
  stream: &mut TlsStream,
  timeout: Option<Duration>,
) -> io::Result<Option<Url>> {
  let mut buffer = [0u8; MAX_REQUEST_URI_BYTES];
  let mut request = Vec::new();
  let read = async {
    loop {
      let size = match stream.read(&mut buffer).await? {
        0 => return Ok(None),
        size => size,
      };

      request.extend_from_slice(&buffer[..size]);

      let request_end = request.windows(2).position(|pair| pair == b"\r\n");
      let uri_length = request_end.unwrap_or_else(|| {
        request.len() - usize::from(request.last() == Some(&b'\r'))
      });

      if uri_length > MAX_REQUEST_URI_BYTES {
        return Err(io::Error::new(
          ErrorKind::InvalidData,
          format!("request URI exceeds {MAX_REQUEST_URI_BYTES} bytes"),
        ));
      }

      if let Some(position) = request_end {
        let request = std::str::from_utf8(&request[..position])
          .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
        let mut url = parse_uri(request)
          .map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;

        if url.path().is_empty() {
          url.set_path("/");
        }

        return Ok(Some(url));
      }
    }
  };

  with_timeout(timeout, read).await?
}

pub fn parse_uri(request: &str) -> Result<Url, String> {
  if !valid_uri_characters(request, false) {
    return Err("request URI contains invalid syntax".into());
  }

  if let Some((_, remainder)) = request.split_once(':') {
    let path_and_query = if let Some(authority) = remainder.strip_prefix("//") {
      let end = authority.find(['/', '?']).unwrap_or(authority.len());

      if authority[..end].contains('@') {
        return Err("request URI must not contain userinfo".into());
      }

      &authority[end..]
    } else {
      remainder
    };

    if path_and_query.contains(['[', ']']) {
      return Err("request URI contains an unescaped bracket".into());
    }
  }

  let url = Url::parse(request).map_err(|error| error.to_string())?;

  if !url.username().is_empty() || url.password().is_some() {
    return Err("request URI must not contain userinfo".into());
  }

  if url.scheme() == "gemini" && url.host_str().is_none_or(str::is_empty) {
    return Err("Gemini request URI requires a host".into());
  }

  Ok(url)
}
