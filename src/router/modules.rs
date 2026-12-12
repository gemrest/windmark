use crate::{
  context::HookContext,
  module::{AsyncModule, Module},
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
  },
};
use tokio::sync::RwLock;

#[derive(Clone, Copy)]
pub enum HookPhase {
  PreRoute,
  PostRoute,
}

#[derive(Default)]
pub struct ModuleRegistry {
  synchronous:  Group,
  asynchronous: Group,
  concurrent:   AtomicBool,
}

#[derive(Default)]
struct Group {
  entries: Mutex<Vec<Arc<Entry>>>,
  permits: RwLock<()>,
}

struct Entry {
  name:     &'static str,
  hooks:    Hooks,
  poisoned: AtomicBool,
}

enum Hooks {
  Synchronous(Box<dyn Module>),
  Asynchronous(Box<dyn AsyncModule>),
}

impl ModuleRegistry {
  pub fn register<M: Module + 'static>(&self, module: M) {
    self.synchronous.push(
      std::any::type_name::<M>(),
      Hooks::Synchronous(Box::new(module)),
    );
  }

  pub fn register_async<M: AsyncModule + 'static>(&self, module: M) {
    self.asynchronous.push(
      std::any::type_name::<M>(),
      Hooks::Asynchronous(Box::new(module)),
    );
  }

  pub fn is_concurrent(&self) -> bool {
    self.concurrent.load(Ordering::Relaxed)
  }

  pub fn set_concurrent(&self, concurrent: bool) {
    self.concurrent.store(concurrent, Ordering::Relaxed);
  }

  pub fn toggle_concurrent(&self) {
    self.concurrent.fetch_xor(true, Ordering::Relaxed);
  }

  pub async fn run(&self, context: &HookContext, phase: HookPhase) {
    for group in [&self.asynchronous, &self.synchronous] {
      if self.is_concurrent() {
        let _permit = group.permits.read().await;

        group.invoke(context, phase).await;
      } else {
        let _permit = group.permits.write().await;

        group.invoke(context, phase).await;
      }
    }
  }
}

impl Group {
  fn entries(&self) -> MutexGuard<'_, Vec<Arc<Entry>>> {
    self.entries.lock().unwrap_or_else(PoisonError::into_inner)
  }

  fn push(&self, name: &'static str, hooks: Hooks) {
    self.entries().push(Arc::new(Entry {
      name,
      hooks,
      poisoned: AtomicBool::new(false),
    }));
  }

  async fn invoke(&self, context: &HookContext, phase: HookPhase) {
    let snapshot = self.entries().clone();

    for entry in snapshot {
      if entry.poisoned.load(Ordering::Acquire) {
        continue;
      }

      let hook = async {
        match (&entry.hooks, phase) {
          (Hooks::Synchronous(module), HookPhase::PreRoute) =>
            module.on_pre_route(context),
          (Hooks::Synchronous(module), HookPhase::PostRoute) =>
            module.on_post_route(context),
          (Hooks::Asynchronous(module), HookPhase::PreRoute) =>
            module.on_pre_route(context).await,
          (Hooks::Asynchronous(module), HookPhase::PostRoute) =>
            module.on_post_route(context).await,
        }
      };

      if let Err(panic) = AssertUnwindSafe(hook).catch_unwind().await {
        entry.poisoned.store(true, Ordering::Release);

        warn!(
          "module `{}` panicked in a request hook and will be skipped",
          entry.name
        );
        std::panic::resume_unwind(panic);
      }
    }
  }
}

#[cfg(test)]
mod tests;
