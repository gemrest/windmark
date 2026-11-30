use crate::handler::Partial;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Partials = Arc<[Arc<dyn Partial>]>;

/// A partial registry holds header or footer partials in registration order.
///
/// A router's registry is shared: clones see each other's additions. A bound
/// server holds a detached registry, which keeps the partials registered at
/// binding and reads them without locking.
#[derive(Clone)]
pub enum PartialRegistry {
  Shared(Arc<Mutex<Partials>>),
  Detached(Partials),
}

impl PartialRegistry {
  pub fn add(&mut self, partial: impl Partial + 'static) {
    let partial: Arc<dyn Partial> = Arc::new(partial);

    match self {
      Self::Shared(partials) => {
        let mut partials = lock(partials);

        *partials = extended(&partials, partial);
      }
      Self::Detached(partials) => *partials = extended(partials, partial),
    }
  }

  /// Return the registered partials. Additions replace the list rather than
  /// changing it, so callers run partials without holding a lock.
  pub fn current(&self) -> Partials {
    match self {
      Self::Shared(partials) => lock(partials).clone(),
      Self::Detached(partials) => partials.clone(),
    }
  }

  pub fn detached(&self) -> Self { Self::Detached(self.current()) }
}

impl Default for PartialRegistry {
  fn default() -> Self { Self::Shared(Arc::new(Mutex::new(Arc::new([])))) }
}

fn extended(partials: &Partials, partial: Arc<dyn Partial>) -> Partials {
  partials.iter().cloned().chain([partial]).collect()
}

/// The lock only guards swapping the list, never running partials, so even a
/// poisoned lock guards a complete list.
fn lock(partials: &Mutex<Partials>) -> MutexGuard<'_, Partials> {
  partials.lock().unwrap_or_else(PoisonError::into_inner)
}
