use crate::{
  context::HookContext,
  module::{AsyncModule, Module},
  runtime::{AsyncMutex, AsyncRwLock},
};
use futures_util::FutureExt;
use log::warn;
use std::{
  panic::AssertUnwindSafe,
  sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
    Mutex,
    MutexGuard,
    PoisonError,
    RwLock,
  },
};

#[derive(Clone, Copy)]
pub enum HookPhase {
  PreRoute,
  PostRoute,
}

/// The registry owns attached modules and schedules their request hooks.
///
/// Clones share registrations and the scheduling mode, so routers, their
/// clones, and running servers all observe the same modules.
#[derive(Clone, Default)]
pub struct ModuleRegistry {
  synchronous:  Arc<Mutex<Vec<SharedModule>>>,
  asynchronous: Arc<AsyncMutex<Vec<SharedAsyncModule>>>,
  scheduling:   Arc<Scheduling>,
}

type SharedModule = Arc<ModuleEntry<dyn Module>>;
type SharedAsyncModule = Arc<ModuleEntry<dyn AsyncModule>>;

struct ModuleEntry<M: ?Sized> {
  name:     &'static str,
  module:   Box<M>,
  poisoned: AtomicBool,
}

/// Exclusive phases take the write permit; concurrent phases share the read
/// permit, so switching modes waits for phases already running.
#[derive(Default)]
struct Scheduling {
  concurrent:   AtomicBool,
  synchronous:  RwLock<()>,
  asynchronous: AsyncRwLock<()>,
}

impl ModuleRegistry {
  pub fn register(&self, module: impl Module + 'static) {
    let entry: SharedModule =
      ModuleEntry::new(std::any::type_name_of_val(&module), Box::new(module));

    self.synchronous_modules().push(entry);
  }

  pub async fn register_async(&self, module: impl AsyncModule + 'static) {
    let entry: SharedAsyncModule =
      ModuleEntry::new(std::any::type_name_of_val(&module), Box::new(module));

    self.asynchronous.lock().await.push(entry);
  }

  pub fn is_concurrent(&self) -> bool {
    self.scheduling.concurrent.load(Ordering::Relaxed)
  }

  pub fn set_concurrent(&self, concurrent: bool) {
    self
      .scheduling
      .concurrent
      .store(concurrent, Ordering::Relaxed);
  }

  /// Flip the mode atomically, since clones may toggle it simultaneously.
  pub fn toggle_concurrent(&self) {
    self
      .scheduling
      .concurrent
      .fetch_xor(true, Ordering::Relaxed);
  }

  /// Run `phase` on every asynchronous module, then every synchronous module,
  /// each in registration order.
  pub async fn run(&self, context: &HookContext, phase: HookPhase) {
    self.run_asynchronous(context, phase).await;
    self.run_synchronous(context, phase);
  }

  async fn run_asynchronous(&self, context: &HookContext, phase: HookPhase) {
    let invoke = async {
      let modules = self.asynchronous.lock().await.clone();

      for module in modules.iter().filter(|module| !module.is_poisoned()) {
        let hook = match phase {
          HookPhase::PreRoute => module.module.on_pre_route(context),
          HookPhase::PostRoute => module.module.on_post_route(context),
        };

        if let Err(panic) = AssertUnwindSafe(hook).catch_unwind().await {
          module.poison();
          std::panic::resume_unwind(panic);
        }
      }
    };

    if self.is_concurrent() {
      let _permit = self.scheduling.asynchronous.read().await;

      invoke.await;
    } else {
      let _permit = self.scheduling.asynchronous.write().await;

      invoke.await;
    }
  }

  /// The list lock is never held while hooks run, so even a poisoned lock
  /// guards a complete list.
  fn synchronous_modules(&self) -> MutexGuard<'_, Vec<SharedModule>> {
    self
      .synchronous
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
  }

  fn run_synchronous(&self, context: &HookContext, phase: HookPhase) {
    let invoke = || {
      let modules = self.synchronous_modules().clone();

      for module in modules.iter().filter(|module| !module.is_poisoned()) {
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
          match phase {
            HookPhase::PreRoute => module.module.on_pre_route(context),
            HookPhase::PostRoute => module.module.on_post_route(context),
          }
        }));

        if let Err(panic) = result {
          module.poison();
          std::panic::resume_unwind(panic);
        }
      }
    };

    if self.is_concurrent() {
      let _permit = self
        .scheduling
        .synchronous
        .read()
        .unwrap_or_else(PoisonError::into_inner);

      invoke();
    } else {
      let _permit = self
        .scheduling
        .synchronous
        .write()
        .unwrap_or_else(PoisonError::into_inner);

      invoke();
    }
  }
}

impl<M: ?Sized> ModuleEntry<M> {
  fn new(name: &'static str, module: Box<M>) -> Arc<Self> {
    Arc::new(Self {
      name,
      module,
      poisoned: AtomicBool::new(false),
    })
  }

  fn is_poisoned(&self) -> bool { self.poisoned.load(Ordering::Acquire) }

  fn poison(&self) {
    self.poisoned.store(true, Ordering::Release);
    warn!(
      "module `{}` panicked in a request hook and will be skipped",
      self.name
    );
  }
}

#[cfg(test)]
mod tests;
