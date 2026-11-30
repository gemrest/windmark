use crate::handler::Partial;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

type Partials = Arc<[Arc<dyn Partial>]>;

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

fn lock(partials: &Mutex<Partials>) -> MutexGuard<'_, Partials> {
  partials.lock().unwrap_or_else(PoisonError::into_inner)
}
