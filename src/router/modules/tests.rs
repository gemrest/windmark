use super::{HookPhase, ModuleRegistry, Scheduling};
use crate::{
  context::HookContext,
  module::{AsyncModule, Module},
  router::Router,
  router_option::RouterOption::AllowConcurrentModules,
};
use std::{
  sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc,
    Arc,
    Mutex,
  },
  time::Duration,
};

const HOOK_TIMEOUT: Duration = Duration::from_secs(5);

fn hook_context() -> HookContext {
  HookContext {
    peer_address: None,
    url:          "gemini://localhost/".parse().unwrap(),
    parameters:   None,
    certificate:  None,
  }
}

struct SchedulingProbe;

impl Module for SchedulingProbe {}

#[async_trait::async_trait]
impl AsyncModule for SchedulingProbe {}

#[test]
fn shared_synchronous_modules_allow_overlapping_invocations() {
  struct SignalingModule(mpsc::Sender<()>);

  impl Module for SignalingModule {
    fn on_pre_route(&self, _: &HookContext) { self.0.send(()).unwrap(); }
  }

  struct BlockingModule {
    entered: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    blocked: AtomicBool,
  }

  impl Module for BlockingModule {
    fn on_pre_route(&self, _: &HookContext) {
      if !self.blocked.swap(true, Ordering::Relaxed) {
        self.entered.send(()).unwrap();
        self
          .release
          .lock()
          .unwrap()
          .recv_timeout(HOOK_TIMEOUT)
          .unwrap();
      }
    }
  }

  let (signal, progress) = mpsc::channel();
  let (entered, entry) = mpsc::channel();
  let (release, resume) = mpsc::channel();
  let registry = ModuleRegistry::default();

  registry.register(SignalingModule(signal));
  registry.register(BlockingModule {
    entered,
    release: Mutex::new(resume),
    blocked: AtomicBool::new(false),
  });
  registry.set_concurrent(true);

  let first_registry = registry.clone();
  let first = std::thread::spawn(move || {
    first_registry.run_synchronous(&hook_context(), HookPhase::PreRoute);
  });

  progress.recv_timeout(HOOK_TIMEOUT).unwrap();
  entry.recv_timeout(HOOK_TIMEOUT).unwrap();

  let second = std::thread::spawn(move || {
    registry.run_synchronous(&hook_context(), HookPhase::PreRoute);
  });
  let advanced = progress.recv_timeout(HOOK_TIMEOUT);

  second.join().unwrap();
  release.send(()).unwrap();
  first.join().unwrap();
  advanced.expect("the first module was blocked by the second module");
}

#[test]
fn module_scheduling_options_are_shared_across_router_clones() {
  let mut router = Router::new();
  let mut cloned = router.clone();
  let enabled = || router.request_handler.modules.is_concurrent();

  assert!(!enabled());
  cloned.add_options(&[AllowConcurrentModules]);
  assert!(enabled());
  cloned.toggle_options(&[AllowConcurrentModules]);
  assert!(!enabled());
  cloned.toggle_options(&[AllowConcurrentModules]);
  assert!(enabled());
  router.remove_options(&[AllowConcurrentModules]);
  assert!(!cloned.request_handler.modules.is_concurrent());
}

#[test]
fn synchronous_hook_phases_take_exclusive_or_shared_permits() {
  struct PermitProbe {
    scheduling: Arc<Scheduling>,
    checks:     Arc<AtomicUsize>,
  }

  impl Module for PermitProbe {
    fn on_pre_route(&self, _: &HookContext) {
      let permits = &self.scheduling.synchronous_permits;

      if self.scheduling.concurrent.load(Ordering::Relaxed) {
        assert!(permits.try_read().is_ok());
        assert!(permits.try_write().is_err());
      } else {
        assert!(permits.try_read().is_err());
      }

      self.checks.fetch_add(1, Ordering::Relaxed);
    }
  }

  let registry = ModuleRegistry::default();
  let checks = Arc::new(AtomicUsize::new(0));

  registry.register(PermitProbe {
    scheduling: registry.scheduling.clone(),
    checks:     checks.clone(),
  });
  registry.run_synchronous(&hook_context(), HookPhase::PreRoute);
  registry.set_concurrent(true);
  registry.run_synchronous(&hook_context(), HookPhase::PreRoute);
  assert_eq!(checks.load(Ordering::Relaxed), 2);
}

#[cfg_attr(feature = "tokio", tokio::test(flavor = "current_thread"))]
#[cfg_attr(feature = "async-std", async_std::test)]
async fn exclusive_async_phases_wait_for_existing_concurrent_phases() {
  use std::{future::Future, pin::pin, task::Poll};

  let registry = ModuleRegistry::default();
  let context = hook_context();

  registry.register_async(SchedulingProbe).await;

  for phase in [HookPhase::PreRoute, HookPhase::PostRoute] {
    let shared = registry.scheduling.asynchronous_permits.read().await;
    let mut dispatch = pin!(registry.run_asynchronous(&context, phase));

    std::future::poll_fn(|context| {
      assert!(dispatch.as_mut().poll(context).is_pending());
      Poll::Ready(())
    })
    .await;
    drop(shared);

    dispatch.await;
  }

  registry.set_concurrent(true);

  let shared = registry.scheduling.asynchronous_permits.read().await;
  let mut concurrent =
    pin!(registry.run_asynchronous(&context, HookPhase::PreRoute));

  std::future::poll_fn(|context| {
    assert!(concurrent.as_mut().poll(context).is_ready());
    Poll::Ready(())
  })
  .await;
  registry.set_concurrent(false);

  let mut exclusive =
    pin!(registry.run_asynchronous(&context, HookPhase::PostRoute));

  std::future::poll_fn(|context| {
    assert!(exclusive.as_mut().poll(context).is_pending());
    Poll::Ready(())
  })
  .await;
  drop(shared);

  exclusive.await;
}

#[cfg_attr(feature = "tokio", tokio::test(flavor = "current_thread"))]
#[cfg_attr(feature = "async-std", async_std::test)]
async fn attached_modules_record_their_type_names() {
  struct Named;

  impl Module for Named {}

  #[async_trait::async_trait]
  impl AsyncModule for Named {}

  let mut router = Router::new();

  router.attach(Named);
  router.attach_async(Named).await;

  let async_name =
    router.request_handler.modules.asynchronous.lock().await[0].name;

  assert!(
    router.request_handler.modules.synchronous.lock().unwrap()[0]
      .name
      .ends_with("::Named")
  );
  assert!(async_name.ends_with("::Named"));
}
