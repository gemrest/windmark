#[derive(Clone, Default)]
pub struct Parameters(Vec<(String, String)>);

impl Parameters {
  #[must_use]
  pub fn get(&self, key: &str) -> Option<&str> {
    self
      .0
      .iter()
      .find(|(k, _)| k == key)
      .map(|(_, v)| v.as_str())
  }

  #[must_use]
  pub const fn is_empty(&self) -> bool { self.0.is_empty() }

  pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
    self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
  }
}

/// Collect route parameters from name and value pairs, for example to build a
/// `RouteContext` in a test.
///
/// ```rust
/// use windmark::context::Parameters;
///
/// let parameters: Parameters = [("id", "42")].into_iter().collect();
///
/// assert_eq!(parameters.get("id"), Some("42"));
/// ```
impl<Name, Value> FromIterator<(Name, Value)> for Parameters
where
  Name: Into<String>,
  Value: Into<String>,
{
  fn from_iter<Pairs>(pairs: Pairs) -> Self
  where Pairs: IntoIterator<Item = (Name, Value)> {
    Self(
      pairs
        .into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect(),
    )
  }
}
