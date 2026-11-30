use crate::{context::Parameters, handler::RouteResponse};
use std::{borrow::Cow, sync::Arc};

#[derive(Clone, Default)]
pub(super) struct Routes {
  exact: matchit::Router<Arc<dyn RouteResponse>>,
  folded: Option<matchit::Router<Arc<dyn RouteResponse>>>,
  registrations: Vec<(String, Arc<dyn RouteResponse>)>,
  pub remove_extra_trailing_slash: bool,
  pub add_missing_trailing_slash: bool,
}

pub(super) struct MatchedRoute<'router> {
  pub handler:    &'router Arc<dyn RouteResponse>,
  pub parameters: Parameters,
}

impl Routes {
  pub fn insert(
    &mut self,
    path: &str,
    handler: Arc<dyn RouteResponse>,
  ) -> Result<(), matchit::InsertError> {
    let path = normalize_pattern(path);
    let inserted = self.insert_into_tables(&path, &handler);

    if inserted.is_ok() {
      self.registrations.push((path, handler));
    } else {
      self.rebuild_tables();
    }

    inserted
  }

  fn insert_into_tables(
    &mut self,
    path: &str,
    handler: &Arc<dyn RouteResponse>,
  ) -> Result<(), matchit::InsertError> {
    if let Some(routes) = &mut self.folded {
      routes.insert(fold_pattern(path), handler.clone())?;
    }

    self.exact.insert(path.to_owned(), handler.clone())
  }

  /// `matchit` changes its tree before it detects an error, so a failed insert
  /// rebuilds both tables from the routes they accepted, in the same order.
  fn rebuild_tables(&mut self) {
    let case_insensitive = self.folded.is_some();

    self.exact = matchit::Router::new();
    self.folded = None;

    for (path, handler) in &self.registrations {
      self
        .exact
        .insert(path.clone(), handler.clone())
        .expect("accepted routes insert again in their original order");
    }

    if case_insensitive {
      self
        .enable_case_insensitive()
        .expect("accepted routes fold again in their original order");
    }
  }

  pub fn enable_case_insensitive(
    &mut self,
  ) -> Result<(), matchit::InsertError> {
    if self.folded.is_some() {
      return Ok(());
    }

    let mut routes = matchit::Router::new();

    for (path, handler) in &self.registrations {
      routes.insert(fold_pattern(path), handler.clone())?;
    }

    self.folded = Some(routes);

    Ok(())
  }

  pub fn disable_case_insensitive(&mut self) { self.folded = None; }

  pub const fn is_case_insensitive(&self) -> bool { self.folded.is_some() }

  #[cfg(test)]
  pub fn pattern_of(&self, handler: &Arc<dyn RouteResponse>) -> Option<&str> {
    self
      .registrations
      .iter()
      .find(|(_, registered)| Arc::ptr_eq(registered, handler))
      .map(|(pattern, _)| pattern.as_str())
  }

  pub fn resolve(
    &self,
    request_path: &str,
  ) -> Result<MatchedRoute<'_>, matchit::MatchError> {
    self.at(request_path).or_else(|error| {
      self
        .fixed_path(request_path)
        .and_then(|fixed_path| self.at(&fixed_path).ok())
        .ok_or(error)
    })
  }

  fn fixed_path(&self, request_path: &str) -> Option<String> {
    if self.remove_extra_trailing_slash
      && request_path.ends_with('/')
      && request_path != "/"
    {
      Some(request_path.trim_end_matches('/').to_owned())
    } else if self.add_missing_trailing_slash && !request_path.ends_with('/') {
      Some(format!("{request_path}/"))
    } else {
      None
    }
  }

  fn at(&self, path: &str) -> Result<MatchedRoute<'_>, matchit::MatchError> {
    let mut offsets = Vec::new();
    let mut lookup = normalize_path(path, Some(&mut offsets));
    let original_position = |lookup_position: usize| {
      if offsets.is_empty() {
        lookup_position
      } else {
        offsets[lookup_position]
      }
    };
    let routes = self.folded.as_ref().map_or(&self.exact, |routes| {
      lookup.to_mut().make_ascii_lowercase();

      routes
    });
    let matched = routes.at(&lookup)?;

    Ok(MatchedRoute {
      handler:    matched.value,
      parameters: original_captures(
        &matched.params,
        &lookup,
        path,
        original_position,
      ),
    })
  }
}

fn original_captures(
  captures: &matchit::Params<'_, '_>,
  lookup: &str,
  original: &str,
  original_position: impl Fn(usize) -> usize,
) -> Parameters {
  Parameters::from_pairs(
    captures
      .iter()
      .map(|(name, value)| {
        let lookup_start = value.as_ptr().addr() - lookup.as_ptr().addr();
        let start = original_position(lookup_start);
        let end = original_position(lookup_start + value.len());

        (name.to_owned(), original[start..end].to_owned())
      })
      .collect(),
  )
}

/// Rewrite segments written in the `:name` and `*name` parameter syntax of
/// matchit 0.7 into their braced form, or return `None` when there are none.
/// Matchit 0.9 treats those segments as literal text, so they would otherwise
/// mount without error and never match.
pub(super) fn braced_legacy_parameters(path: &str) -> Option<String> {
  if !path.split('/').any(is_legacy_parameter) {
    return None;
  }

  let segments = path.split('/').map(|segment| {
    if is_legacy_parameter(segment) {
      format!("{{{}}}", segment.strip_prefix(':').unwrap_or(segment))
    } else {
      segment.to_owned()
    }
  });

  Some(segments.collect::<Vec<_>>().join("/"))
}

fn is_legacy_parameter(segment: &str) -> bool {
  segment.len() > 1 && segment.starts_with([':', '*'])
}

fn normalize_pattern(path: &str) -> String {
  map_static_text(path, |text| normalize_path(text, None))
}

fn normalize_path<'path>(
  path: &'path str,
  mut offsets: Option<&mut Vec<usize>>,
) -> Cow<'path, str> {
  if !path.contains('%') {
    return Cow::Borrowed(path);
  }

  let bytes = path.as_bytes();
  let mut normalized = Vec::with_capacity(bytes.len());
  let mut position = 0;

  if let Some(offsets) = &mut offsets {
    offsets.reserve(bytes.len() + 1);
    offsets.push(0);
  }

  while position < bytes.len() {
    if bytes[position] == b'%' {
      if let Some(digits) = bytes.get(position + 1..position + 3) {
        if let (Some(high), Some(low)) = (
          (digits[0] as char).to_digit(16),
          (digits[1] as char).to_digit(16),
        ) {
          let decoded = u8::try_from(high * 16 + low)
            .expect("two hex digits fit in a byte");

          if decoded.is_ascii_alphanumeric() || b"-._~".contains(&decoded) {
            normalized.push(decoded);

            if let Some(offsets) = &mut offsets {
              offsets.push(position + 3);
            }
          } else {
            normalized.extend([
              b'%',
              digits[0].to_ascii_uppercase(),
              digits[1].to_ascii_uppercase(),
            ]);

            if let Some(offsets) = &mut offsets {
              offsets.extend([position + 1, position + 2, position + 3]);
            }
          }

          position += 3;

          continue;
        }
      }
    }

    normalized.push(bytes[position]);

    if let Some(offsets) = &mut offsets {
      offsets.push(position + 1);
    }

    position += 1;
  }

  Cow::Owned(
    String::from_utf8(normalized)
      .expect("normalising ASCII escapes preserves UTF-8"),
  )
}

fn fold_pattern(path: &str) -> String {
  map_static_text(path, |text| Cow::Owned(text.to_ascii_lowercase()))
}

/// Apply `transform` to the static text of a route pattern, copying `{name}`
/// and `{*name}` parameters through unchanged. Escaped braces (`{{` and `}}`)
/// are static text.
fn map_static_text(
  pattern: &str,
  transform: impl Fn(&str) -> Cow<'_, str>,
) -> String {
  let mut mapped = String::with_capacity(pattern.len());
  let mut remainder = pattern;

  while let Some(start) = find_parameter(remainder) {
    let end = remainder[start..]
      .find('}')
      .map_or(remainder.len(), |length| start + length + 1);

    mapped.push_str(&transform(&remainder[..start]));
    mapped.push_str(&remainder[start..end]);

    remainder = &remainder[end..];
  }

  mapped.push_str(&transform(remainder));

  mapped
}

fn find_parameter(pattern: &str) -> Option<usize> {
  let bytes = pattern.as_bytes();
  let mut position = 0;

  while position < bytes.len() {
    if bytes[position] == b'{' {
      if bytes.get(position + 1) != Some(&b'{') {
        return Some(position);
      }

      position += 1;
    }

    position += 1;
  }

  None
}
