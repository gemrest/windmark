use crate::handler::Partial;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Partials = Arc<[Arc<dyn Partial>]>;

/// A partial registry holds header or footer partials in registration order.
///
/// Clones share registrations, so partials added through one router clone
/// appear in the others. A detached registry keeps the partials registered so
/// far and ignores later additions; bound servers use one.
#[derive(Clone)]
pub struct PartialRegistry(Arc<Mutex<Partials>>);

impl PartialRegistry {
  pub fn add(&self, partial: impl Partial + 'static) {
    let mut partials = self.guarded_partials();
    let mut extended = partials.to_vec();

    extended.push(Arc::new(partial));

    *partials = extended.into();
  }

  /// Return the registered partials. Additions replace the list rather than
  /// changing it, so callers can run partials without holding the lock.
  pub fn current(&self) -> Partials { self.guarded_partials().clone() }

  pub fn detached(&self) -> Self { Self(Arc::new(Mutex::new(self.current()))) }

  /// The lock only guards swapping the list, never running partials, so even
  /// a poisoned lock guards a complete list.
  fn guarded_partials(&self) -> MutexGuard<'_, Partials> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }
}

impl Default for PartialRegistry {
  fn default() -> Self { Self(Arc::new(Mutex::new(Arc::new([])))) }
}
