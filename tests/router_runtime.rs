use openssl::{
  asn1::Asn1Time,
  ec::{EcGroup, EcKey},
  hash::MessageDigest,
  nid::Nid,
  pkey::PKey,
  ssl::{SslAcceptor, SslConnector, SslMethod, SslVerifyMode},
  x509::{X509NameBuilder, X509},
};
use std::{
  io::{Read, Write},
  net::{SocketAddr, TcpListener, TcpStream},
  sync::{Arc, Mutex},
  time::{Duration, Instant},
};
use windmark::{
  context::{HookContext, RouteContext},
  module::{AsyncModule, Module},
  response::Response,
  router::{Router, Server},
  router_option::RouterOption,
};

type Events = Arc<Mutex<Vec<&'static str>>>;

struct Observer(Events);

impl Module for Observer {
  fn on_attach(&mut self, _: &mut Router) {
    self.0.lock().unwrap().push("attach");
  }

  fn on_pre_route(&self, context: &HookContext) {
    if context.url.path() == "/Users/Alice" {
      assert_eq!(
        context.parameters.as_ref().unwrap().get("Name"),
        Some("Alice")
      );
    }

    self.0.lock().unwrap().push("module-pre");
  }

  fn on_post_route(&self, context: &HookContext) {
    if context.url.path() == "/Users/Alice" {
      assert_eq!(
        context.parameters.as_ref().unwrap().get("Name"),
        Some("Alice")
      );
    }

    self.0.lock().unwrap().push("module-post");
  }
}

struct AsyncObserver {
  events:      Events,
  initialized: bool,
}

#[async_trait::async_trait]
impl AsyncModule for AsyncObserver {
  async fn on_attach(&mut self, _: &mut Router) {
    self.initialized = true;

    self.events.lock().unwrap().push("async-attach");
  }

  async fn on_pre_route(&self, _: &HookContext) {
    assert!(self.initialized);
    self.events.lock().unwrap().push("async-pre");
  }

  async fn on_post_route(&self, _: &HookContext) {
    self.events.lock().unwrap().push("async-post");
  }
}

fn acceptor() -> SslAcceptor {
  let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
  let key = PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap();
  let mut name = X509NameBuilder::new().unwrap();

  name.append_entry_by_text("CN", "localhost").unwrap();

  let name = name.build();
  let mut certificate = X509::builder().unwrap();

  certificate.set_version(2).unwrap();
  certificate.set_subject_name(&name).unwrap();
  certificate.set_issuer_name(&name).unwrap();
  certificate.set_pubkey(&key).unwrap();
  certificate
    .set_not_before(&Asn1Time::days_from_now(0).unwrap())
    .unwrap();
  certificate
    .set_not_after(&Asn1Time::days_from_now(1).unwrap())
    .unwrap();
  certificate.sign(&key, MessageDigest::sha256()).unwrap();

  let mut builder =
    SslAcceptor::mozilla_intermediate(SslMethod::tls()).unwrap();

  builder.set_certificate(&certificate.build()).unwrap();
  builder.set_private_key(&key).unwrap();
  builder.build()
}

fn request(address: SocketAddr, path: &str, expected: &[u8]) {
  request_chunks(
    address,
    &[format!("gemini://localhost{path}\r\n").as_bytes()],
    expected,
  );
}

fn connect_tcp(address: SocketAddr) -> TcpStream {
  let timeout = Duration::from_secs(5);
  let stream = TcpStream::connect_timeout(&address, timeout).unwrap();

  stream.set_read_timeout(Some(timeout)).unwrap();
  stream.set_write_timeout(Some(timeout)).unwrap();

  stream
}

fn connect(address: SocketAddr) -> openssl::ssl::SslStream<TcpStream> {
  connector()
    .connect("localhost", connect_tcp(address))
    .unwrap()
}

fn connector() -> SslConnector {
  let mut connector = SslConnector::builder(SslMethod::tls()).unwrap();

  connector.set_verify(SslVerifyMode::NONE);

  connector.build()
}

fn request_chunks(address: SocketAddr, chunks: &[&[u8]], expected: &[u8]) {
  exchange(connect(address), chunks, expected);
}

fn exchange(
  mut stream: openssl::ssl::SslStream<TcpStream>,
  chunks: &[&[u8]],
  expected: &[u8],
) {
  let mut output = vec![0; expected.len()];

  for chunk in chunks {
    stream.write_all(chunk).unwrap();
  }

  stream.read_exact(&mut output).unwrap();
  assert_eq!(output, expected);
  assert_eq!(stream.read(&mut [0]).unwrap(), 0);
  assert!(stream
    .get_shutdown()
    .contains(openssl::ssl::ShutdownState::RECEIVED));
}

async fn bind(router: &mut Router) -> Server {
  router.set_listener_address("127.0.0.1");
  router.set_port(0);
  router.set_ssl_acceptor(acceptor());

  router.bind().await.unwrap()
}

async fn serve_requests(
  mut router: Router,
  client: impl FnOnce(SocketAddr) + Send + 'static,
) {
  let bound = bind(&mut router).await;

  serve_bound_requests(bound, client).await;
}

async fn serve_bound_requests(
  bound: Server,
  client: impl FnOnce(SocketAddr) + Send + 'static,
) {
  let address = bound.local_addr().unwrap();
  let server = tokio::spawn(bound.run_until(std::future::pending()));
  let result = tokio::task::spawn_blocking(move || client(address)).await;

  server.abort();
  result.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn callbacks_partials_and_case_folding_keep_their_existing_order() {
  let events: Events = Arc::default();
  let mut router = Router::new();

  router.add_options(&[RouterOption::AllowCaseInsensitiveLookup]);
  router.attach(Observer(events.clone()));
  router
    .attach_async(AsyncObserver {
      events:      events.clone(),
      initialized: false,
    })
    .await;

  let recorded = events.clone();

  router.set_pre_route_callback(move |_: &HookContext| {
    recorded.lock().unwrap().push("callback-pre");
  });

  let recorded = events.clone();

  router.add_header(move |_: &RouteContext| {
    recorded.lock().unwrap().push("header");
    "HEADER".to_owned()
  });

  let recorded = events.clone();

  router.add_footer(move |_: &RouteContext| {
    recorded.lock().unwrap().push("footer");
    "FOOTER".to_owned()
  });

  let recorded = events.clone();

  router.mount("/users/{Name}", move |context: RouteContext| {
    recorded.lock().unwrap().push("route");
    Response::success(context.parameters.get("Name").unwrap())
  });

  let recorded = events.clone();

  router.mount("/binary", move |_| {
    recorded.lock().unwrap().push("route");
    Response::binary_success([0, 0xff], "application/octet-stream")
  });

  let recorded = events.clone();

  router.set_post_route_callback(
    move |_: &HookContext, response: &mut Response| {
      recorded.lock().unwrap().push("callback-post");

      if let Some(content) = response.content_mut() {
        content.push('!');
      }
    },
  );
  serve_requests(router, move |address| {
    request(
      address,
      "/Users/Alice",
      b"20 text/gemini; charset=utf-8; lang=en\r\nHEADER\nAlice!\nFOOTER\n",
    );
    request(
      address,
      "/binary",
      b"20 application/octet-stream\r\n\x00\xff",
    );
  })
  .await;
  assert_eq!(
    *events.lock().unwrap(),
    [
      "attach",
      "async-attach",
      "async-pre",
      "module-pre",
      "callback-pre",
      "header",
      "footer",
      "route",
      "async-post",
      "module-post",
      "callback-post",
      "async-pre",
      "module-pre",
      "callback-pre",
      "header",
      "footer",
      "route",
      "async-post",
      "module-post",
      "callback-post",
    ]
  );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn request_framing_handles_split_characters_and_terminates_errors() {
  let mut router = Router::new();

  router.mount("/caf%C3%A9", |_| Response::success("accepted"));
  router.set_error_handler(|_| Response::not_found("unmatched"));
  serve_requests(router, |address| {
    let unmatched = b"51 unmatched\r\n";
    let invalid_utf8 = b"gemini://localhost/\xff";
    let invalid_url = "relative";
    let utf8_error = format!(
      "59 The server (Windmark) received a bad request: {}\r\n",
      std::str::from_utf8(invalid_utf8.as_slice()).unwrap_err()
    );
    let url_error = format!(
      "59 The server (Windmark) received a bad request: {}\r\n",
      url::Url::parse(invalid_url).unwrap_err()
    );
    let prefix = "gemini://localhost/";
    let maximum_url = format!("{prefix}{}", "a".repeat(1024 - prefix.len()));

    assert_eq!(maximum_url.len(), 1024);
    request_chunks(
      address,
      &[b"gemini://localhost/caf%C", b"3%A9\r", b"\n"],
      b"20 text/gemini; charset=utf-8; lang=en\r\naccepted\n",
    );
    request_chunks(address, &[invalid_utf8, b"\r\n"], utf8_error.as_bytes());
    request_chunks(
      address,
      &[invalid_url.as_bytes(), b"\r\n"],
      url_error.as_bytes(),
    );
    request_chunks(address, &[maximum_url.as_bytes(), b"\r", b"\n"], unmatched);

    let mut followed_by_extra_bytes = b"gemini://localhost/\r\n".to_vec();

    followed_by_extra_bytes.extend_from_slice(&[b'x'; 1024]);
    request_chunks(address, &[&followed_by_extra_bytes], unmatched);
    request_chunks(
      address,
      &[maximum_url.as_bytes(), b"a\r\n"],
      b"59 The server (Windmark) received a bad request: request URI exceeds 1024 bytes\r\n",
    );
  })
  .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cloned_routers_retain_partials_and_running_servers_keep_their_snapshot(
) {
  let mut router = Router::new();

  router.mount("/", |_| Response::success("BODY"));
  router.add_header(|_: &windmark::context::RouteContext| "HEADER".to_owned());
  router.add_footer(|_: &windmark::context::RouteContext| "FOOTER".to_owned());

  let mut registration = router.clone();

  serve_requests(router.clone(), move |address| {
    let expected =
      b"20 text/gemini; charset=utf-8; lang=en\r\nHEADER\nBODY\nFOOTER\n";

    request(address, "/", expected);
    registration.add_header(|_: &windmark::context::RouteContext| {
      "SECOND HEADER".to_owned()
    });
    registration.add_footer(|_: &windmark::context::RouteContext| {
      "SECOND FOOTER".to_owned()
    });
    request(address, "/", expected);
  })
  .await;

  for configured in [router.clone(), router] {
    serve_requests(configured, |address| {
      request(
        address,
        "/",
        b"20 text/gemini; charset=utf-8; lang=en\r\nHEADER\nSECOND HEADER\nBODY\nFOOTER\nSECOND FOOTER\n",
      );
    })
    .await;
  }
}

struct GatedModule {
  second:     bool,
  post_route: bool,
  gate:       Arc<tokio::sync::Notify>,
  entered:    std::sync::mpsc::Sender<()>,
  events:     Arc<Mutex<Vec<(bool, String)>>>,
}

impl GatedModule {
  async fn run_hook(&self, context: &HookContext, post_route: bool) {
    if self.post_route != post_route {
      return;
    }

    self
      .events
      .lock()
      .unwrap()
      .push((self.second, context.url.path().to_owned()));

    if self.second && context.url.path() == "/first" {
      self.entered.send(()).unwrap();
      self.gate.notified().await;
    }
  }
}

#[async_trait::async_trait]
impl AsyncModule for GatedModule {
  async fn on_pre_route(&self, context: &HookContext) {
    self.run_hook(context, false).await;
  }

  async fn on_post_route(&self, context: &HookContext) {
    self.run_hook(context, true).await;
  }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shared_async_modules_allow_progress_in_both_hook_phases() {
  for post_route in [false, true] {
    let mut router = Router::new();
    let gate = Arc::new(tokio::sync::Notify::default());
    let route_gate = Arc::new(tokio::sync::Notify::default());
    let (route_entered, route_entry) = std::sync::mpsc::channel();
    let events = Arc::new(Mutex::new(Vec::new()));
    let (entered, entry) = std::sync::mpsc::channel();

    router.add_options(&[RouterOption::AllowConcurrentModules]);
    router.set_error_handler(|_| Response::success("BODY"));

    let route_wait = route_gate.clone();

    router.mount("/second", move |_| {
      let route_wait = route_wait.clone();
      let route_entered = route_entered.clone();

      async move {
        if post_route {
          route_entered.send(()).unwrap();
          route_wait.notified().await;
        }

        Response::success("BODY")
      }
    });

    for second in [false, true] {
      let module = GatedModule {
        second,
        post_route,
        gate: gate.clone(),
        entered: entered.clone(),
        events: events.clone(),
      };

      router.attach_async(module).await;
    }

    serve_requests(router, move |address| {
      let expected = b"20 text/gemini; charset=utf-8; lang=en\r\nBODY\n";
      let timeout = Duration::from_secs(5);
      let second_request = b"gemini://localhost/second\r\n";
      let mut first = connect(address);
      let mut second = connect(address);

      if post_route {
        second.write_all(second_request).unwrap();
        route_entry.recv_timeout(timeout).unwrap();
      }

      first.write_all(b"gemini://localhost/first\r\n").unwrap();
      entry.recv_timeout(timeout).unwrap();

      if post_route {
        route_gate.notify_one();
      } else {
        second.write_all(second_request).unwrap();
      }

      exchange(second, &[], expected);
      gate.notify_one();
      exchange(first, &[], expected);
      assert_eq!(
        *events.lock().unwrap(),
        [
          (false, "/first".to_owned()),
          (true, "/first".to_owned()),
          (false, "/second".to_owned()),
          (true, "/second".to_owned())
        ]
      );
    })
    .await;
  }
}

struct PanickingModule {
  post_route: bool,
  calls:      Events,
}

impl Module for PanickingModule {
  fn on_pre_route(&self, context: &HookContext) {
    self.calls.lock().unwrap().push("pre");
    assert!(
      self.post_route || context.url.path() != "/panic",
      "pre-route panic"
    );
  }

  fn on_post_route(&self, context: &HookContext) {
    self.calls.lock().unwrap().push("post");
    assert!(
      !self.post_route || context.url.path() != "/panic",
      "post-route panic"
    );
  }
}

#[async_trait::async_trait]
impl AsyncModule for PanickingModule {
  async fn on_pre_route(&self, context: &HookContext) {
    Module::on_pre_route(self, context);
  }

  async fn on_post_route(&self, context: &HookContext) {
    Module::on_post_route(self, context);
  }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn poisoned_modules_are_skipped_without_disabling_other_modules() {
  use openssl::ssl::ErrorCode;

  for (asynchronous, post_route) in
    [(false, false), (false, true), (true, false), (true, true)]
  {
    let mut router = Router::new();
    let events = Arc::new(Mutex::new(Vec::new()));
    let calls = Events::default();
    let panicking = PanickingModule {
      post_route,
      calls: calls.clone(),
    };

    router.set_error_handler(|_| Response::success("BODY"));

    if asynchronous {
      router.attach_async(panicking).await;
    } else {
      router.attach(panicking);
    }

    router.attach(Observer(events.clone()));
    serve_requests(router, move |address| {
      let expected = b"20 text/gemini; charset=utf-8; lang=en\r\nBODY\n";
      let expected_calls: &[&str] = if post_route {
        &["pre", "post"]
      } else {
        &["pre"]
      };
      let mut stream = connect(address);

      stream.write_all(b"gemini://localhost/panic\r\n").unwrap();

      let error = stream.ssl_read(&mut [0]).unwrap_err();

      assert!(
        matches!(
          error.code(),
          ErrorCode::SSL | ErrorCode::SYSCALL | ErrorCode::ZERO_RETURN
        ),
        "{error}"
      );
      assert_eq!(*calls.lock().unwrap(), expected_calls);
      request(address, "/panic", expected);
      events.lock().unwrap().clear();
      request(address, "/healthy", expected);
      assert_eq!(*events.lock().unwrap(), ["module-pre", "module-post"]);
      assert_eq!(*calls.lock().unwrap(), expected_calls);
    })
    .await;
  }
}

mod named_routes {
  use rossweisse::route;
  use windmark::{context::RouteContext, response::Response};

  #[rossweisse::router]
  pub struct Capsule;

  #[rossweisse::router]
  impl Capsule {
    #[rossweisse::route(index)]
    pub fn index(_: RouteContext) -> Response { Response::success("INDEX") }

    #[route]
    pub fn about(_: RouteContext) -> Response { Response::success("ABOUT") }

    #[route]
    pub fn __router_index(_: RouteContext) -> Response {
      Response::success("ORDINARY")
    }
  }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn index_route_attributes_preserve_names_and_select_the_root_path() {
  let mut capsule = named_routes::Capsule::new();

  serve_requests(capsule.router().clone(), |address| {
    for (path, body) in [
      ("", "INDEX"),
      ("/", "INDEX"),
      ("/about", "ABOUT"),
      ("/__router_index", "ORDINARY"),
    ] {
      request(
        address,
        path,
        format!("20 text/gemini; charset=utf-8; lang=en\r\n{body}\n")
          .as_bytes(),
      );
    }
  })
  .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connection_deadlines_release_stalled_handshakes_and_requests() {
  let mut router = Router::new();
  let mut limits = windmark::router::ConnectionLimits::default();
  let timeout = Duration::from_secs(1);

  limits.max_connections = std::num::NonZeroUsize::new(1);
  limits.handshake_timeout = Some(timeout);
  limits.request_timeout = Some(timeout);
  limits.shutdown_timeout = Some(timeout);

  router.set_connection_limits(limits);
  router.mount("/", |_| Response::success("ready"));
  serve_requests(router, |address| {
    let mut stalled = connect_tcp(address);
    let result = stalled.read(&mut [0]);

    assert!(
      matches!(result, Ok(0))
        || result.is_err_and(|error| {
          error.kind() == std::io::ErrorKind::ConnectionReset
        })
    );

    let mut stalled = connect(address);

    stalled.write_all(b"gemini://localhost/").unwrap();

    let started = Instant::now();
    let result = stalled.read(&mut [0]);

    assert!(result.is_err() || matches!(result, Ok(0)));
    assert!(started.elapsed() < Duration::from_secs(4));
    request(
      address,
      "/",
      b"20 text/gemini; charset=utf-8; lang=en\r\nready\n",
    );
  })
  .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connection_admission_caps_active_handlers() {
  use openssl::ssl::{ErrorCode, HandshakeError};
  use std::{io::ErrorKind, sync::mpsc};

  for maximum in [None, std::num::NonZeroUsize::new(1)] {
    let mut router = Router::new();
    let mut limits = windmark::router::ConnectionLimits::default();
    let (entered, entry) = mpsc::channel();
    let release = Arc::new(tokio::sync::Notify::new());
    let gate = release.clone();

    limits.max_connections = maximum;

    router.set_connection_limits(limits);
    router.mount("/first", move |_| {
      let gate = gate.clone();

      entered.send(()).unwrap();

      async move {
        gate.notified().await;

        Response::success("ready")
      }
    });
    router.mount("/second", |_| Response::success("ready"));
    serve_requests(router, move |address| {
      let expected = b"20 text/gemini; charset=utf-8; lang=en\r\nready\n";
      let timeout = Duration::from_secs(5);
      let mut first = connect(address);

      first.write_all(b"gemini://localhost/first\r\n").unwrap();
      entry.recv_timeout(timeout).unwrap();

      if maximum.is_some() {
        let queued = connect_tcp(address);

        queued.set_nonblocking(true).unwrap();

        let Err(HandshakeError::WouldBlock(handshake)) =
          connector().connect("localhost", queued)
        else {
          panic!("the second handshake did not wait for admission");
        };
        let socket = handshake.get_ref();

        assert_eq!(handshake.error().code(), ErrorCode::WANT_READ);
        socket.set_nonblocking(false).unwrap();
        socket
          .set_read_timeout(Some(Duration::from_millis(250)))
          .unwrap();
        assert!(matches!(
          socket.peek(&mut [0]).unwrap_err().kind(),
          ErrorKind::WouldBlock | ErrorKind::TimedOut
        ));
        socket.set_read_timeout(Some(timeout)).unwrap();
        release.notify_one();
        exchange(
          handshake.handshake().unwrap(),
          &[b"gemini://localhost/second\r\n"],
          expected,
        );
      } else {
        request(address, "/second", expected);
        release.notify_one();
      }

      exchange(first, &[], expected);
    })
    .await;
  }
}

#[test]
fn shutdown_needs_no_timer_when_the_drain_is_empty_or_disabled() {
  let runtime = tokio::runtime::Builder::new_current_thread()
    .enable_io()
    .build()
    .unwrap();
  let mut router = Router::new();
  let mut limits = windmark::router::ConnectionLimits::default();

  limits.drain_timeout = Duration::from_secs(1);

  router.set_connection_limits(limits);

  let empty = runtime.block_on(bind(&mut router));

  runtime.block_on(empty.run_until(std::future::ready(())));

  let server = runtime.block_on(bind(&mut Router::new()));
  let address = server.local_addr().unwrap();
  let (connected, shutdown) = tokio::sync::oneshot::channel();
  let client = runtime.spawn_blocking(move || {
    let connection = connect(address);

    connected.send(()).unwrap();

    connection
  });

  runtime.block_on(server.run_until(async { shutdown.await.unwrap() }));
  drop(runtime.block_on(client).unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_drains_completed_handlers_and_cancels_unfinished_handlers() {
  use std::sync::atomic::{AtomicBool, Ordering};

  struct Completion(Arc<AtomicBool>);

  impl Drop for Completion {
    fn drop(&mut self) { self.0.store(true, Ordering::SeqCst); }
  }

  for finish in [true, false] {
    let started = Arc::new(tokio::sync::Notify::new());
    let stopping = started.clone();
    let dropped = Arc::new(AtomicBool::new(false));
    let observed = dropped.clone();
    let mut router = Router::new();
    let mut limits = windmark::router::ConnectionLimits::default();

    limits.drain_timeout = Duration::from_millis(100);

    router.set_connection_limits(limits);
    router.mount("/", move |_| {
      let completion = Completion(dropped.clone());
      let started = started.clone();

      async move {
        started.notify_one();

        if finish {
          tokio::time::sleep(Duration::from_millis(10)).await;
        } else {
          std::future::pending::<()>().await;
        }

        drop(completion);

        Response::success("finished")
      }
    });

    let bound = bind(&mut router).await;
    let address = bound.local_addr().unwrap();
    let server = tokio::spawn(bound.run_until(stopping.notified_owned()));

    tokio::task::spawn_blocking(move || {
      let mut stream = connect(address);
      let started = Instant::now();

      if finish {
        exchange(
          stream,
          &[b"gemini://localhost/\r\n"],
          b"20 text/gemini; charset=utf-8; lang=en\r\nfinished\n",
        );
      } else {
        stream.write_all(b"gemini://localhost/\r\n").unwrap();

        let result = stream.read(&mut [0]);

        assert!(result.is_err() || matches!(result, Ok(0)));
        assert!(started.elapsed() < Duration::from_secs(2));
      }

      assert!(observed.load(Ordering::SeqCst));
    })
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), server)
      .await
      .unwrap()
      .unwrap();
  }
}

#[tokio::test]
async fn dropping_the_server_cancels_an_active_handler() {
  let started = Arc::new(tokio::sync::Notify::new());
  let entered = started.clone();
  let mut router = Router::new();

  router.mount("/", move |_| {
    let entered = entered.clone();

    async move {
      entered.notify_one();

      std::future::pending::<Response>().await
    }
  });

  let server = bind(&mut router).await;
  let address = server.local_addr().unwrap();
  let task = tokio::spawn(server.run_until(std::future::pending()));
  let client = tokio::task::spawn_blocking(move || {
    let mut stream = connect(address);

    stream.write_all(b"gemini://localhost/\r\n").unwrap();

    stream.read(&mut [0])
  });

  tokio::time::timeout(Duration::from_secs(5), started.notified())
    .await
    .unwrap();
  task.abort();
  assert!(task.await.unwrap_err().is_cancelled());

  let result = tokio::time::timeout(Duration::from_secs(2), client)
    .await
    .unwrap()
    .unwrap();

  assert!(result.is_err() || matches!(result, Ok(0)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalid_response_headers_become_complete_failure_responses() {
  let mut router = Router::new();

  router.mount("/status", |_| Response::new(99, "invalid"));
  router.mount("/metadata", |_| {
    let mut response = Response::success("must not escape");

    response.with_mime("text/gemini\r\nINJECTED");

    response
  });
  serve_requests(router, |address| {
    for path in ["/status", "/metadata"] {
      request(
        address,
        path,
        b"40 The server could not encode the response\r\n",
      );
    }
  })
  .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn startup_preserves_an_existing_logger() {
  pretty_env_logger::formatted_builder()
    .parse_filters("off")
    .try_init()
    .unwrap();

  for _ in 0..2 {
    let mut router = Router::new();

    router.mount("/", |_| Response::success("ready"));
    serve_requests(router, |address| {
      request(
        address,
        "/",
        b"20 text/gemini; charset=utf-8; lang=en\r\nready\n",
      );
    })
    .await;
  }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn write_deadlines_release_connections_when_clients_stop_reading() {
  use std::num::NonZeroUsize;
  use windmark::router::ConnectionLimits;

  let mut limits = ConnectionLimits::default();

  limits.max_connections = NonZeroUsize::new(1);
  limits.write_timeout = Some(Duration::from_millis(50));

  let mut router = Router::new();

  router.set_connection_limits(limits);
  router.mount("/large", |_| {
    Response::binary_success(
      vec![0; 32 * 1024 * 1024],
      "application/octet-stream",
    )
  });
  router.mount("/", |_| Response::success("ready"));
  serve_requests(router, |address| {
    let mut stalled = connect(address);

    stalled.write_all(b"gemini://localhost/large\r\n").unwrap();

    let started = Instant::now();

    request(
      address,
      "/",
      b"20 text/gemini; charset=utf-8; lang=en\r\nready\n",
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    drop(stalled);
  })
  .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bound_servers_own_their_ports_and_report_binding_errors() {
  let mut router = Router::new();
  let server = bind(&mut router).await;
  let address = server.local_addr().unwrap();

  assert_ne!(address.port(), 0);
  router.set_port(address.port());
  assert!(router.bind().await.is_err());
  drop(server);

  let rebound = router.bind().await.unwrap();

  assert_eq!(rebound.local_addr().unwrap(), address);
  rebound.run_until(std::future::ready(())).await;

  let listener = TcpListener::bind(address).unwrap();

  assert_eq!(listener.local_addr().unwrap(), address);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn binding_captures_routes_but_preserves_shared_module_registration() {
  let mut router = Router::new();
  let events: Events = Arc::default();

  router.set_error_handler(|_| Response::success("before"));

  let first = bind(&mut router).await;

  router.mount("/", |_| Response::success("after"));

  let second = router.bind().await.unwrap();

  assert_ne!(first.local_addr().unwrap(), second.local_addr().unwrap());
  router.attach(Observer(events.clone()));
  drop(router);
  serve_bound_requests(first, |address| {
    request(
      address,
      "/",
      b"20 text/gemini; charset=utf-8; lang=en\r\nbefore\n",
    );
  })
  .await;
  serve_bound_requests(second, |address| {
    request(
      address,
      "/",
      b"20 text/gemini; charset=utf-8; lang=en\r\nafter\n",
    );
  })
  .await;
  assert_eq!(
    *events.lock().unwrap(),
    [
      "attach",
      "module-pre",
      "module-post",
      "module-pre",
      "module-post"
    ]
  );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn default_acceptor_identifies_clients_and_enforces_modern_tls() {
  use openssl::ssl::SslVersion;

  let credentials = acceptor();
  let mut router = Router::new();

  router.set_certificate(
    String::from_utf8(
      credentials
        .context()
        .certificate()
        .unwrap()
        .to_pem()
        .unwrap(),
    )
    .unwrap(),
  );
  router.set_private_key(
    String::from_utf8(
      credentials
        .context()
        .private_key()
        .unwrap()
        .private_key_to_pem_pkcs8()
        .unwrap(),
    )
    .unwrap(),
  );
  router.set_listener_address("127.0.0.1");
  router.set_port(0);
  router.mount("/", |_| Response::success("ready"));
  router.mount("/identity", |context| {
    if let Some(certificate) = context.certificate {
      Response::binary_success(
        certificate.to_der().unwrap(),
        "application/pkix-cert",
      )
    } else {
      Response::client_certificate_required("Identify yourself")
    }
  });

  let bound = router.bind().await.unwrap();

  serve_bound_requests(bound, |address| {
    let client = acceptor();
    let certificate = client.context().certificate().unwrap();
    let mut connector = SslConnector::builder(SslMethod::tls()).unwrap();

    connector.set_verify(SslVerifyMode::NONE);
    connector.set_certificate(certificate).unwrap();
    connector
      .set_private_key(client.context().private_key().unwrap())
      .unwrap();

    let connection = connector
      .build()
      .connect("localhost", connect_tcp(address))
      .unwrap();
    let mut expected = b"20 application/pkix-cert\r\n".to_vec();

    expected.extend(certificate.to_der().unwrap());
    exchange(connection, &[b"gemini://localhost/identity\r\n"], &expected);
    request(address, "/identity", b"60 Identify yourself\r\n");

    for (version, cipher, accepted) in [
      (SslVersion::TLS1_2, "ECDHE-ECDSA-AES128-GCM-SHA256", true),
      (SslVersion::TLS1_3, "DEFAULT", true),
      (SslVersion::TLS1_2, "ECDHE-ECDSA-AES128-SHA", false),
      (SslVersion::TLS1_1, "ALL:@SECLEVEL=0", false),
      (SslVersion::TLS1, "ALL:@SECLEVEL=0", false),
    ] {
      let mut connector = SslConnector::builder(SslMethod::tls()).unwrap();

      connector.set_verify(SslVerifyMode::NONE);
      connector.set_min_proto_version(Some(version)).unwrap();
      connector.set_max_proto_version(Some(version)).unwrap();
      connector.set_cipher_list(cipher).unwrap();

      let connection =
        connector.build().connect("localhost", connect_tcp(address));

      if accepted {
        exchange(
          connection.unwrap(),
          &[b"gemini://localhost/\r\n"],
          b"20 text/gemini; charset=utf-8; lang=en\r\nready\n",
        );
      } else {
        assert!(connection.is_err());
      }
    }
  })
  .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn protocol_validation_and_normalization_apply_on_the_wire() {
  let mut router = Router::new();

  router.mount("/literal/{{braces}}/{Name}.PNG", |context| {
    Response::success(context.parameters.get("Name").unwrap())
  });
  router.mount("/redirect", |_| Response::temporary_redirect("1:foo"));
  router.mount("/authority", |_| {
    Response::temporary_redirect("gemini://a@b@c/")
  });
  router.mount("/wildcard", |_| Response::binary_success("body", "text/*"));
  router.mount("/language", |_| {
    Response::binary_success("body", "text/gemini; lang=bogus_tag")
  });
  router.mount("/charset", |_| {
    let mut response = Response::success("café");

    response.with_character_set("iso-8859-1");

    response
  });
  router.mount("/encoded", |_| {
    let mut response = Response::binary_success([0xe9], "text/plain");

    response.with_character_set("iso-8859-1");

    response
  });
  router.mount("/caf%C3%A9/~user/{Name}", |context| {
    Response::success(context.parameters.get("Name").unwrap())
  });
  serve_requests(router, |address| {
    for path in [
      "/redirect",
      "/authority",
      "/wildcard",
      "/language",
      "/charset",
    ] {
      request(
        address,
        path,
        b"40 The server could not encode the response\r\n",
      );
    }

    request(
      address,
      "/literal/%7bbraces%7D/Alice.PNG",
      b"20 text/gemini; charset=utf-8; lang=en\r\nAlice\n",
    );
    request(
      address,
      "/encoded",
      b"20 text/plain; charset=iso-8859-1\r\n\xe9",
    );
    request(
      address,
      "/caf%c3%a9/%7euser/%41lice",
      b"20 text/gemini; charset=utf-8; lang=en\r\n%41lice\n",
    );
  })
  .await;
}
