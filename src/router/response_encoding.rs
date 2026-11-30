//! This module encodes a handler's response as Gemini wire bytes.

use crate::{
  context::RouteContext,
  handler::Partial,
  response::{Response, SUCCESS},
};
use log::error;
use std::{fmt::Write, sync::Arc};

const ENCODING_FAILURE: &str = "The server could not encode the response";

/// Encode `content` with its status line, replacing a response whose header
/// cannot be encoded with a temporary failure.
pub fn encode_response(
  content: Response,
  default_character_set: &str,
  default_languages: &str,
  header: &str,
  footer: &str,
) -> Vec<u8> {
  let (content, status_line) =
    match status_line(&content, default_character_set, default_languages) {
      Ok(line) => (content, line),
      Err(error) => {
        error!("response encoding error: {error}");

        let failure = Response::temporary_failure(ENCODING_FAILURE);
        let line = format!("{} {ENCODING_FAILURE}", failure.status());

        (failure, line)
      }
    };

  serialize_response(content, &status_line, header, footer)
}

/// Render header partials, each on its own line.
pub fn render_header(
  partials: &[Arc<dyn Partial>],
  context: &RouteContext,
) -> String {
  let mut header = String::new();

  for partial in partials {
    writeln!(&mut header, "{}", partial.call(context))
      .expect("writing to a string cannot fail");
  }

  header
}

pub fn render_footer(
  partials: &[Arc<dyn Partial>],
  context: &RouteContext,
) -> String {
  partials
    .iter()
    .map(|partial| partial.call(context))
    .collect::<Vec<_>>()
    .join("\n")
}

pub fn serialize_response(
  content: Response,
  status_line: &str,
  header: &str,
  footer: &str,
) -> Vec<u8> {
  let mut response = Vec::with_capacity(
    status_line.len() + content.body_capacity(header, footer) + 2,
  );

  response.extend_from_slice(status_line.as_bytes());
  response.extend_from_slice(b"\r\n");
  content.append_body(&mut response, header, footer);
  drop(content);

  response
}

/// Build a protocol-valid response header from the handler's response.
pub fn status_line(
  content: &Response,
  default_character_set: &str,
  default_languages: &str,
) -> Result<String, &'static str> {
  let status = content.status();

  if content.is_success() {
    let metadata =
      response_metadata(content, default_character_set, default_languages)?;

    return Ok(format!("{SUCCESS} {metadata}"));
  }

  if !matches!(status, 10 | 11 | 30 | 31 | 40..=44 | 50..=53 | 59..=62) {
    return Err("undefined response status");
  }

  let metadata = content
    .content()
    .unwrap_or_default()
    .lines()
    .next()
    .unwrap_or_default();

  if metadata.chars().any(char::is_control) {
    return Err("response metadata contains a control character");
  }

  if matches!(status, 10 | 11 | 30 | 31) && metadata.is_empty() {
    return Err("input prompts and redirect targets must not be empty");
  }

  if matches!(status, 30 | 31) && !super::uri::valid_uri_reference(metadata) {
    return Err("invalid redirect URI reference");
  }

  if metadata.is_empty() {
    Ok(status.to_string())
  } else {
    Ok(format!("{status} {metadata}"))
  }
}

fn response_metadata(
  content: &Response,
  default_character_set: &str,
  default_languages: &str,
) -> Result<String, &'static str> {
  let text_payload = content.has_text_body();
  let media_type = content.mime().unwrap_or(if text_payload {
    "text/gemini"
  } else {
    "application/octet-stream"
  });

  if !media_type.is_ascii() || media_type.chars().any(char::is_control) {
    return Err("invalid response media type or parameters");
  }

  let media_type = media_type
    .parse::<mime::Mime>()
    .map_err(|_| "invalid response media type or parameters")?;

  if media_type.type_() == mime::STAR || media_type.subtype() == mime::STAR {
    return Err("response media type must not contain a wildcard");
  }

  let mut parameters = Vec::<(String, String)>::new();

  for (name, value) in media_type.params() {
    if parameters
      .iter()
      .any(|(existing, _)| name == existing.as_str())
    {
      return Err("duplicate response media type parameter");
    }

    let mut decoded = String::new();
    let mut characters = value.as_str().chars();

    while let Some(character) = characters.next() {
      decoded.push(if character == '\\' {
        characters
          .next()
          .ok_or("invalid quoted media type parameter")?
      } else {
        character
      });
    }

    parameters.push((name.as_str().to_ascii_lowercase(), decoded));
  }

  let language_override =
    content.languages().map(|languages| languages.join(","));

  for (name, explicit, fallback) in [
    ("charset", content.character_set(), default_character_set),
    ("lang", language_override.as_deref(), default_languages),
  ] {
    let existing = parameters
      .iter()
      .position(|(parameter, _)| parameter == name);

    if let Some(value) = explicit
      .or_else(|| (text_payload && existing.is_none()).then_some(fallback))
    {
      if let Some(position) = existing {
        parameters.remove(position);
      }

      if name != "lang" || !value.is_empty() {
        parameters.push((name.to_owned(), value.to_owned()));
      }
    }
  }

  let mut metadata = media_type.essence_str().to_owned();

  for (name, value) in parameters {
    if !value.is_ascii() || value.chars().any(char::is_control) {
      return Err("invalid response media type parameter");
    }

    if text_payload && name == "charset" && !value.eq_ignore_ascii_case("utf-8")
    {
      return Err("string responses require the UTF-8 character set");
    }

    if media_type.essence_str() == "text/gemini"
      && name == "lang"
      && value
        .split(',')
        .any(|language| language_tags::LanguageTag::parse(language).is_err())
    {
      return Err("invalid response language tag");
    }

    write!(&mut metadata, "; {name}={}", mime_parameter(&value))
      .expect("writing to a string cannot fail");
  }

  metadata
    .parse::<mime::Mime>()
    .map_err(|_| "invalid response media type or parameters")?;

  Ok(metadata)
}

fn mime_parameter(value: &str) -> String {
  if !value.is_empty()
    && value.bytes().all(|byte| {
      byte.is_ascii_graphic() && !b"()<>@,;:\\\"/[]?=".contains(&byte)
    })
  {
    value.to_owned()
  } else {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('\"', "\\\""))
  }
}

#[cfg(test)]
mod tests;
