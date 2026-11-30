use crate::handler::Partial;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A partial registry holds header or footer partials in registration order.
///
/// Clones share registrations, so partials added through one router clone
/// appear in the others. A bound server keeps the snapshot taken at binding.
#[derive(Clone, Default)]
pub struct PartialRegistry(Arc<Mutex<Vec<Arc<dyn Partial>>>>);

impl PartialRegistry {
  pub fn add(&self, partial: impl Partial + 'static) {
    self.partials().push(Arc::new(partial));
  }

  pub fn snapshot(&self) -> Arc<[Arc<dyn Partial>]> {
    self.partials().as_slice().into()
  }

  /// The lock is never held while partials run, so even a poisoned lock
  /// guards a complete list.
  fn partials(&self) -> MutexGuard<'_, Vec<Arc<dyn Partial>>> {
    self.0.lock().unwrap_or_else(PoisonError::into_inner)
  }
}
