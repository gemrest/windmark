use super::{HookPhase, ModuleRegistry};
use crate::{
  context::HookContext,
  module::{AsyncModule, Module},
  router::Router,
  router_option::RouterOption::AllowConcurrentModules,
};
use std::{
  sync::{
    atomic::{AtomicBool, Ordering},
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_synchronous_modules_allow_overlapping_invocations() {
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
  let registry = Arc::new(ModuleRegistry::default());

  registry.register(SignalingModule(signal));
  registry.register(BlockingModule {
    entered,
    release: Mutex::new(resume),
    blocked: AtomicBool::new(false),
  });
  registry.set_concurrent(true);

  let first_registry = registry.clone();
  let first = tokio::spawn(async move {
    first_registry
      .run(&hook_context(), HookPhase::PreRoute)
      .await;
  });

  progress.recv_timeout(HOOK_TIMEOUT).unwrap();
  entry.recv_timeout(HOOK_TIMEOUT).unwrap();

  let second = tokio::spawn(async move {
    registry.run(&hook_context(), HookPhase::PreRoute).await;
  });
  let advanced = progress.recv_timeout(HOOK_TIMEOUT);

  second.await.unwrap();
  release.send(()).unwrap();
  first.await.unwrap();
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

#[tokio::test]
async fn exclusive_phases_wait_for_existing_concurrent_phases() {
  use futures_util::{stream::FuturesUnordered, FutureExt, StreamExt};

  let registry = ModuleRegistry::default();
  let context = hook_context();

  registry.register(SchedulingProbe);
  registry.register_async(SchedulingProbe);

  for group in [&registry.asynchronous, &registry.synchronous] {
    for phase in [HookPhase::PreRoute, HookPhase::PostRoute] {
      let shared = group.permits.read().await;
      let mut waiting = FuturesUnordered::new();

      registry.set_concurrent(true);
      assert!(registry.run(&context, phase).now_or_never().is_some());
      registry.set_concurrent(false);
      waiting.push(registry.run(&context, phase));
      assert!(waiting.next().now_or_never().is_none());
      drop(shared);

      let resumed = tokio::time::timeout(HOOK_TIMEOUT, waiting.next()).await;

      assert_eq!(resumed.unwrap(), Some(()));
    }
  }
}

#[tokio::test]
async fn attached_modules_record_their_type_names() {
  let mut router = Router::new();

  router.attach(SchedulingProbe);
  router.attach_async(SchedulingProbe).await;

  let modules = &router.request_handler.modules;

  for group in [&modules.synchronous, &modules.asynchronous] {
    assert!(group.entries()[0].name.ends_with("::SchedulingProbe"));
  }
}

#[tokio::test]
async fn a_panic_while_creating_a_hook_disables_only_that_module() {
  use futures_util::FutureExt;
  use std::{future::Future, panic::AssertUnwindSafe, pin::Pin};

  struct Eager;

  impl AsyncModule for Eager {
    fn on_pre_route<'module, 'context, 'future>(
      &'module self,
      _: &'context HookContext,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'future>>
    where
      'module: 'future,
      'context: 'future,
      Self: 'future,
    {
      panic!("creating the hook failed");
    }
  }

  struct Healthy(mpsc::Sender<()>);

  #[async_trait::async_trait]
  impl AsyncModule for Healthy {
    async fn on_pre_route(&self, _: &HookContext) { self.0.send(()).unwrap(); }
  }

  let registry = ModuleRegistry::default();
  let context = hook_context();
  let (signal, calls) = mpsc::channel();

  registry.register_async(Eager);
  registry.register_async(Healthy(signal));

  let first = registry.run(&context, HookPhase::PreRoute);

  assert!(AssertUnwindSafe(first).catch_unwind().await.is_err());
  assert!(calls.try_recv().is_err());
  registry.run(&context, HookPhase::PreRoute).await;
  calls.try_recv().unwrap();
}
