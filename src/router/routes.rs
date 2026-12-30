use crate::{context::Parameters, handler::RouteResponse};
use std::{borrow::Cow, sync::Arc};

#[derive(Clone, Default)]
pub(super) struct Routes {
  // Folded patterns can hide conflicts that would prevent switching back.
  exact: matchit::Router<usize>,
  folded: Option<matchit::Router<usize>>,
  registrations: Vec<(String, Arc<dyn RouteResponse>)>,
  pub remove_extra_trailing_slash: bool,
  pub add_missing_trailing_slash: bool,
}

pub(super) struct MatchedRoute<'router> {
  #[cfg(test)]
  pub pattern:    &'router str,
  pub handler:    &'router dyn RouteResponse,
  pub parameters: Parameters,
}

impl Routes {
  pub fn insert(
    &mut self,
    path: &str,
    handler: Arc<dyn RouteResponse>,
  ) -> Result<(), matchit::InsertError> {
    let path = normalize_pattern(path);
    let inserted = self.insert_into_tables(&path);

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
  ) -> Result<(), matchit::InsertError> {
    let index = self.registrations.len();

    if let Some(routes) = &mut self.folded {
      routes.insert(fold_pattern(path), index)?;
    }

    self.exact.insert(path.to_owned(), index)
  }

  fn build_table(
    &self,
    pattern: fn(&str) -> String,
  ) -> Result<matchit::Router<usize>, matchit::InsertError> {
    let mut routes = matchit::Router::new();

    for (index, (path, _)) in self.registrations.iter().enumerate() {
      routes.insert(pattern(path), index)?;
    }

    Ok(routes)
  }

  // A failed matchit insertion can leave the tree partially modified.
  fn rebuild_tables(&mut self) {
    self.exact = self
      .build_table(str::to_owned)
      .expect("accepted routes insert again in their original order");

    if self.folded.is_some() {
      self.folded = Some(
        self
          .build_table(fold_pattern)
          .expect("accepted routes fold again in their original order"),
      );
    }
  }

  pub fn enable_case_insensitive(
    &mut self,
  ) -> Result<(), matchit::InsertError> {
    if self.folded.is_none() {
      self.folded = Some(self.build_table(fold_pattern)?);
    }

    Ok(())
  }

  pub fn disable_case_insensitive(&mut self) { self.folded = None; }

  pub const fn is_case_insensitive(&self) -> bool { self.folded.is_some() }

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
    let registration = &self.registrations[*matched.value];

    Ok(MatchedRoute {
      #[cfg(test)]
      pattern:              &registration.0,
      handler:              registration.1.as_ref(),
      parameters:           original_captures(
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
  captures
    .iter()
    .map(|(name, value)| {
      let lookup_start = value.as_ptr().addr() - lookup.as_ptr().addr();
      let start = original_position(lookup_start);
      let end = original_position(lookup_start + value.len());

      (name, &original[start..end])
    })
    .collect()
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
  map_static_text(path, |text| {
    let normalized = normalize_path(text, None);

    if normalized.contains(['{', '}']) {
      Cow::Owned(normalized.replace("{{", "%7B").replace("}}", "%7D"))
    } else {
      normalized
    }
  })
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
/// and `{*name}` parameters through unchanged, including escaped braces.
fn map_static_text(
  pattern: &str,
  transform: impl Fn(&str) -> Cow<'_, str>,
) -> String {
  let mut mapped = String::with_capacity(pattern.len());
  let mut remainder = pattern;

  while let Some(start) = find_unescaped_brace(remainder, b'{') {
    let end = find_unescaped_brace(&remainder[start..], b'}')
      .map_or(remainder.len(), |length| start + length + 1);

    mapped.push_str(&transform(&remainder[..start]));
    mapped.push_str(&remainder[start..end]);

    remainder = &remainder[end..];
  }

  mapped.push_str(&transform(remainder));

  mapped
}

fn find_unescaped_brace(pattern: &str, brace: u8) -> Option<usize> {
  let bytes = pattern.as_bytes();
  let mut position = 0;

  while position < bytes.len() {
    let start = position;

    while bytes.get(position) == Some(&brace) {
      position += 1;
    }

    if !(position - start).is_multiple_of(2) {
      return Some(if brace == b'{' { position - 1 } else { start });
    }

    position += 1;
  }

  None
}
