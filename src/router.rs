use crate::{
  context::{ErrorContext, HookContext, RouteContext},
  handler::{ErrorResponse, Partial, PostRouteHook, PreRouteHook},
  module::{AsyncModule, Module},
  response::Response,
  router_option::RouterOption,
  runtime::TcpListener,
};
use openssl::ssl::SslAcceptor;
use std::{
  collections::HashSet,
  error::Error,
  future::IntoFuture,
  sync::{Arc, Mutex},
};

mod connection_limits;
mod connections;
mod modules;
mod request;
mod request_handler;
mod response_encoding;
mod routes;
mod server;
mod tls;

pub use connection_limits::ConnectionLimits;
use modules::ModuleRegistry;
use request_handler::RequestHandler;
use routes::Routes;
pub use server::Server;
use tls::{PemSource, TlsConfiguration};

/// A router dispatches requests through its handlers, partials, and modules.
///
/// Requests must contain an absolute URI of at most 1024 bytes, excluding
/// CRLF, without userinfo or a fragment. Non-ASCII characters must be
/// percent-encoded. Other schemes remain available to proxy handlers.
#[derive(Clone)]
pub struct Router {
  routes:                 Routes,
  error_handler:          Arc<dyn ErrorResponse>,
  tls:                    TlsConfiguration,
  headers:                Arc<Mutex<Vec<Arc<dyn Partial>>>>,
  footers:                Arc<Mutex<Vec<Arc<dyn Partial>>>>,
  pre_route_callback:     Arc<dyn PreRouteHook>,
  post_route_callback:    Arc<dyn PostRouteHook>,
  character_set:          String,
  languages:              Vec<String>,
  port:                   u16,
  modules:                ModuleRegistry,
  trailing_slash_options: HashSet<RouterOption>,
  listener_address:       String,
  connection_limits:      ConnectionLimits,
}

impl Router {
  /// Create a new `Router`.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new(); 
  /// ```
  #[must_use]
  pub fn new() -> Self { Self::default() }

  /// Set the filename of the private key file, replacing any inline key.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_private_key_file("windmark_private.pem");
  /// ```
  pub fn set_private_key_file(
    &mut self,
    private_key_file_name: impl Into<String> + AsRef<str>,
  ) -> &mut Self {
    self.tls.private_key = PemSource::File(private_key_file_name.into());

    self
  }

  /// Set the content of the private key.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_private_key("..."); 
  /// ```
  pub fn set_private_key(
    &mut self,
    private_key_content: impl Into<String> + AsRef<str>,
  ) -> &mut Self {
    self.tls.private_key = PemSource::Inline(private_key_content.into());

    self
  }

  /// Set the filename of the certificate chain file, replacing any inline
  /// chain.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_certificate_file("windmark_public.pem");
  /// ```
  pub fn set_certificate_file(
    &mut self,
    certificate_name: impl Into<String> + AsRef<str>,
  ) -> &mut Self {
    self.tls.certificate_chain = PemSource::File(certificate_name.into());

    self
  }

  /// Set a PEM certificate chain, with the server certificate first.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_certificate("..."); 
  /// ```
  pub fn set_certificate(
    &mut self,
    certificate_content: impl Into<String> + AsRef<str>,
  ) -> &mut Self {
    self.tls.certificate_chain = PemSource::Inline(certificate_content.into());

    self
  }

  /// Map routes to URL paths.
  ///
  /// This method supports both synchronous and asynchronous handlers.
  /// Percent-escape case and escaped unreserved characters are normalised
  /// for matching. Captures retain their original spelling; escaped slashes
  /// remain distinct from path separators.
  ///
  /// Routes capture a segment with `{name}`, which may carry a static prefix
  /// or suffix (`/img-{id}.png`), and the rest of the path with a trailing
  /// `{*name}`. Write `{{` and `}}` for literal braces.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use windmark::response::Response;
  ///
  /// windmark::router::Router::new()
  ///   .mount("/", |_| {
  ///     async { Response::success("This is the index page!") }
  ///   })
  ///   .mount("/about", |_| async { Response::success("About that...") })
  ///   .mount("/users/{name}", |context| {
  ///     Response::success(format!(
  ///       "Hello, {}!",
  ///       context.parameters.get("name").unwrap_or_default()
  ///     ))
  ///   });
  /// ```
  ///
  /// # Panics
  ///
  /// This method panics if the route is invalid or conflicts with a mounted
  /// route after URI normalisation, including conflicts under case-insensitive
  /// matching when enabled. It also panics if a segment starts with `:` or
  /// `*`, the parameter syntax Windmark used before 0.10.
  pub fn mount<R>(
    &mut self,
    route: impl Into<String> + AsRef<str>,
    handler: impl Fn(RouteContext) -> R + Send + Sync + 'static,
  ) -> &mut Self
  where
    R: IntoFuture<Output = Response> + Send + 'static,
    <R as IntoFuture>::IntoFuture: Send,
  {
    let route = route.into();

    if let Some(braced_route) = routes::braced_legacy_parameters(&route) {
      panic!(
        "route `{route}` uses the removed `:name` or `*name` parameter \
         syntax; write `{braced_route}` instead"
      );
    }

    self
      .routes
      .insert(
        &route,
        Arc::new(move |context: RouteContext| handler(context).into_future()),
      )
      .expect("failed to mount route");

    self
  }

  /// Set the handler for unmatched routes. Transport errors and route panics
  /// do not invoke this handler.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_error_handler(|_| {
  ///   windmark::response::Response::success("You have encountered an error!")
  /// });
  /// ```
  pub fn set_error_handler<R>(
    &mut self,
    handler: impl Fn(ErrorContext) -> R + Send + Sync + 'static,
  ) -> &mut Self
  where
    R: IntoFuture<Output = Response> + Send + 'static,
    <R as IntoFuture>::IntoFuture: Send,
  {
    self.error_handler =
      Arc::new(move |context| handler(context).into_future());

    self
  }

  /// Add a header for the `Router` which should be displayed on every route.
  ///
  /// # Panics
  ///
  /// May panic if the header cannot be added.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().add_header(
  ///   |context: &windmark::context::RouteContext| {
  ///     format!("This is displayed at the top of {}!", context.url.path())
  ///   },
  /// );
  /// ```
  pub fn add_header(&mut self, handler: impl Partial + 'static) -> &mut Self {
    (*self.headers.lock().expect("headers lock poisoned"))
      .push(Arc::new(handler));

    self
  }

  /// Add a footer for the `Router` which should be displayed on every route.
  ///
  /// # Panics
  ///
  /// This method panics if the footer registry lock has been poisoned.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().add_footer(
  ///   |context: &windmark::context::RouteContext| {
  ///     format!("This is displayed at the bottom of {}!", context.url.path())
  ///   },
  /// );
  /// ```
  pub fn add_footer(&mut self, handler: impl Partial + 'static) -> &mut Self {
    (*self.footers.lock().expect("footers lock poisoned"))
      .push(Arc::new(handler));

    self
  }

  /// Run the `Router` and wait for requests.
  ///
  /// Under the default Tokio runtime, the server runs until it receives an
  /// interrupt (Ctrl+C / SIGINT), at which point it stops accepting new
  /// connections and drains for the configured period before returning. The
  /// default drain period is zero. The `async-std` runtime runs until the
  /// process is terminated; use `run_until` for application-controlled
  /// shutdown.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().run(); 
  /// ```
  ///
  /// # Panics
  ///
  /// This method panics if a partial registry lock has been poisoned.
  ///
  /// # Errors
  ///
  /// This method returns an error if TLS configuration or listener binding
  /// fails.
  pub async fn run(&mut self) -> Result<(), Box<dyn Error>> {
    let server = self.bind().await?;

    server.run().await;

    Ok(())
  }

  /// Set connection limits for subsequent server starts.
  ///
  /// # Examples
  ///
  /// ```rust
  /// let mut limits = windmark::router::ConnectionLimits::default();
  ///
  /// limits.max_connections = std::num::NonZeroUsize::new(256);
  /// limits.request_timeout = Some(std::time::Duration::from_secs(30));
  /// limits.drain_timeout = std::time::Duration::from_secs(5);
  ///
  /// windmark::router::Router::new().set_connection_limits(limits);
  /// ```
  pub const fn set_connection_limits(
    &mut self,
    limits: ConnectionLimits,
  ) -> &mut Self {
    self.connection_limits = limits;

    self
  }

  /// Serve requests until `shutdown` completes, then drain active connections
  /// for the configured period. Remaining handler futures are cancelled.
  /// Dropping this future also cancels the server's connection tasks.
  ///
  /// # Errors
  ///
  /// This method returns an error if TLS configuration or listener binding
  /// fails.
  ///
  /// # Panics
  ///
  /// This method panics if a partial registry lock has been poisoned.
  pub async fn run_until(
    &mut self,
    shutdown: impl std::future::Future<Output = ()>,
  ) -> Result<(), Box<dyn Error>> {
    let server = self.bind().await?;

    server.run_until(shutdown).await;

    Ok(())
  }

  /// Bind a server using the current configuration.
  ///
  /// Routes, callbacks, partials, TLS settings, and connection limits are
  /// captured at binding. Module registrations and module scheduling remain
  /// shared with this router and its clones. State owned by handlers and
  /// partials also retains its existing sharing semantics.
  ///
  /// The returned server owns the listener independently of this router.
  /// Set the port to zero and call `Server::local_addr` to discover an
  /// operating-system-assigned port before serving requests.
  ///
  /// # Errors
  ///
  /// This method returns an error if TLS configuration or listener binding
  /// fails.
  ///
  /// # Panics
  ///
  /// This method panics if a partial registry lock has been poisoned.
  pub async fn bind(&self) -> Result<Server, Box<dyn Error>> {
    let acceptor = self.tls.acceptor()?;
    let listener =
      TcpListener::bind(format!("{}:{}", self.listener_address, self.port))
        .await?;
    let handler = Arc::new(RequestHandler::snapshot(self));

    Ok(Server {
      listener,
      handler,
      acceptor,
    })
  }

  /// Use a custom `SslAcceptor` instead of building one from the credentials.
  ///
  /// # Examples
  ///
  /// ```rust,no_run
  /// use openssl::ssl;
  ///
  /// windmark::router::Router::new().set_ssl_acceptor({
  ///   let mut builder =
  ///     ssl::SslAcceptor::mozilla_intermediate_v5(ssl::SslMethod::tls()).unwrap();
  ///
  ///   builder
  ///     .set_private_key_file("windmark_private.pem", ssl::SslFiletype::PEM)
  ///     .unwrap();
  ///   builder
  ///     .set_certificate_file("windmark_public.pem", ssl::SslFiletype::PEM)
  ///     .unwrap();
  ///   builder.check_private_key().unwrap();
  ///
  ///   builder.build()
  /// });
  /// ```
  pub fn set_ssl_acceptor(&mut self, ssl_acceptor: SslAcceptor) -> &mut Self {
    self.tls.custom_acceptor = Some(Arc::new(ssl_acceptor));

    self
  }

  /// Set a callback to run before a request is dispatched, even if the request
  /// does not match a route.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use log::info;
  ///
  /// windmark::router::Router::new().set_pre_route_callback(
  ///   |context: &windmark::context::HookContext| {
  ///     info!(
  ///       "accepted connection from {}",
  ///       context.peer_address.unwrap().ip(),
  ///     )
  ///   },
  /// );
  /// ```
  pub fn set_pre_route_callback(
    &mut self,
    callback: impl PreRouteHook + 'static,
  ) -> &mut Self {
    self.pre_route_callback = Arc::new(callback);

    self
  }

  /// Set a callback to modify the response after the handler, before
  /// serialisation and delivery.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use log::info;
  ///
  /// windmark::router::Router::new().set_post_route_callback(
  ///   |context: &windmark::context::HookContext,
  ///    _content: &mut windmark::response::Response| {
  ///     info!(
  ///       "closed connection from {}",
  ///       context.peer_address.unwrap().ip(),
  ///     )
  ///   },
  /// );
  /// ```
  pub fn set_post_route_callback(
    &mut self,
    callback: impl PostRouteHook + 'static,
  ) -> &mut Self {
    self.post_route_callback = Arc::new(callback);

    self
  }

  /// Attach a stateless module to a `Router`.
  ///
  /// A module is an extension or middleware to a `Router`. Modules get full
  /// access to the `Router`, but can be extended by a third party.
  ///
  /// # Examples
  ///
  /// ## Integrated Module
  ///
  /// ```rust
  /// use windmark::response::Response;
  ///
  /// windmark::router::Router::new().attach_stateless(|r| {
  ///   r.mount(
  ///     "/module",
  ///     Box::new(|_| Response::success("This is a module!")),
  ///   );
  ///   r.set_error_handler(Box::new(|_| {
  ///     Response::not_found(
  ///       "This error handler has been implemented by a module!",
  ///     )
  ///   }));
  /// });
  /// ```
  ///
  /// ## External Module
  ///
  /// ```rust
  /// use windmark::response::Response;
  ///
  /// mod windmark_example {
  ///   pub fn module(router: &mut windmark::router::Router) {
  ///     router.mount(
  ///       "/module",
  ///       Box::new(|_| {
  ///         windmark::response::Response::success("This is a module!")
  ///       }),
  ///     );
  ///   }
  /// }
  ///
  /// windmark::router::Router::new().attach_stateless(windmark_example::module);
  /// ```
  pub fn attach_stateless<F>(&mut self, mut module: F) -> &mut Self
  where F: FnMut(&mut Self) {
    module(self);

    self
  }

  /// Attach a stateful module and await its initialisation before registering
  /// its request hooks.
  ///
  /// Like a stateless module, a stateful module extends a `Router` and gets
  /// full access to it during attachment. Third parties can provide modules
  /// with hooks that run during a request's lifecycle. Stateful modules retain
  /// state between hook calls.
  ///
  /// # Panics
  ///
  /// May panic if the stateful module cannot be attached.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use std::sync::atomic::{AtomicUsize, Ordering};
  /// use windmark::{context::HookContext, router::Router};
  ///
  /// #[derive(Default)]
  /// struct Clicker {
  ///   clicks: AtomicUsize,
  /// }
  ///
  /// #[async_trait::async_trait]
  /// impl windmark::module::AsyncModule for Clicker {
  ///   async fn on_pre_route(&self, context: &HookContext) {
  ///     let clicks = self.clicks.fetch_add(1, Ordering::Relaxed) + 1;
  ///
  ///     log::info!("{} is click number {clicks}", context.url.path());
  ///   }
  /// }
  ///
  /// # #[windmark::main]
  /// # async fn main() {
  /// Router::new().attach_async(Clicker::default()).await;
  /// # }
  /// ```
  ///
  /// `examples/async_stateful_module.rs` implements every hook.
  pub async fn attach_async(
    &mut self,
    mut module: impl AsyncModule + 'static,
  ) -> &mut Self {
    module.on_attach(self).await;
    self.modules.register_async(module).await;

    self
  }

  /// Attach a stateful module to a `Router`.
  ///
  /// Like a stateless module, a stateful module extends a `Router` and gets
  /// full access to it during attachment. Third parties can provide modules
  /// with hooks that run during a request's lifecycle. Stateful modules retain
  /// state between hook calls.
  ///
  /// # Panics
  ///
  /// May panic if the stateful module cannot be attached.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use std::sync::atomic::{AtomicUsize, Ordering};
  /// use windmark::{context::HookContext, router::Router};
  ///
  /// #[derive(Default)]
  /// struct Clicker {
  ///   clicks: AtomicUsize,
  /// }
  ///
  /// impl windmark::module::Module for Clicker {
  ///   fn on_pre_route(&self, context: &HookContext) {
  ///     let clicks = self.clicks.fetch_add(1, Ordering::Relaxed) + 1;
  ///
  ///     log::info!("{} is click number {clicks}", context.url.path());
  ///   }
  /// }
  ///
  /// Router::new().attach(Clicker::default());
  /// ```
  ///
  /// `examples/stateful_module.rs` implements every hook.
  pub fn attach(&mut self, mut module: impl Module + 'static) -> &mut Self {
    module.on_attach(self);
    self.modules.register(module);

    self
  }

  /// Specify a custom character set.
  ///
  /// A character set specified in a [`Response`] or its MIME parameters
  /// overrides this setting.
  ///
  /// The default character set is `"utf-8"`.
  /// String responses require UTF-8. To serve another encoding, use a binary
  /// response with an explicit character set; its bytes are sent unchanged.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_character_set("utf-8"); 
  /// ```
  pub fn set_character_set(
    &mut self,
    character_set: impl Into<String> + AsRef<str>,
  ) -> &mut Self {
    self.character_set = character_set.into();

    self
  }

  /// Specify a custom language.
  ///
  /// Languages specified in a [`Response`] or its MIME parameters override
  /// this setting. Router defaults apply only to string responses.
  ///
  /// The default language is `"en"`.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_languages(["en"]); 
  /// ```
  pub fn set_languages<S>(&mut self, language: impl AsRef<[S]>) -> &mut Self
  where S: Into<String> + AsRef<str> {
    self.languages = language
      .as_ref()
      .iter()
      .map(|s| s.as_ref().to_string())
      .collect::<Vec<String>>();

    self
  }

  /// Specify a custom port.
  ///
  /// The default port is `1965`.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_port(1965); 
  /// ```
  pub const fn set_port(&mut self, port: u16) -> &mut Self {
    self.port = port;

    self
  }

  /// Add optional features to the router.
  ///
  /// # Panics
  ///
  /// This method panics if enabling case-insensitive matching would make
  /// existing routes conflict. Case-insensitive matching remains disabled
  /// when validation fails.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use windmark::router_option::RouterOption;
  ///
  /// windmark::router::Router::new()
  ///   .add_options(&[RouterOption::RemoveExtraTrailingSlash]);
  /// ```
  pub fn add_options(&mut self, options: &[RouterOption]) -> &mut Self {
    for option in options {
      self.set_option(*option, true);
    }

    self
  }

  /// Toggle optional features for the router.
  ///
  /// # Panics
  ///
  /// This method panics if enabling case-insensitive matching would make
  /// existing routes conflict. Case-insensitive matching remains disabled
  /// when validation fails.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use windmark::router_option::RouterOption;
  ///
  /// windmark::router::Router::new()
  ///   .toggle_options(&[RouterOption::RemoveExtraTrailingSlash]);
  /// ```
  pub fn toggle_options(&mut self, options: &[RouterOption]) -> &mut Self {
    for option in options {
      if *option == RouterOption::AllowConcurrentModules {
        self.modules.toggle_concurrent();
      } else {
        self.set_option(*option, !self.is_option_enabled(*option));
      }
    }

    self
  }

  /// Remove optional features from the router.
  ///
  /// # Examples
  ///
  /// ```rust
  /// use windmark::router_option::RouterOption;
  ///
  /// windmark::router::Router::new()
  ///   .remove_options(&[RouterOption::RemoveExtraTrailingSlash]);
  /// ```
  pub fn remove_options(&mut self, options: &[RouterOption]) -> &mut Self {
    for option in options {
      self.set_option(*option, false);
    }

    self
  }

  /// Each option's state lives with the component it configures, so this
  /// match is the only place that maps an option to its owner.
  fn is_option_enabled(&self, option: RouterOption) -> bool {
    match option {
      RouterOption::AllowCaseInsensitiveLookup =>
        self.routes.is_case_insensitive(),
      RouterOption::AllowConcurrentModules => self.modules.is_concurrent(),
      RouterOption::RemoveExtraTrailingSlash
      | RouterOption::AddMissingTrailingSlash =>
        self.trailing_slash_options.contains(&option),
    }
  }

  fn set_option(&mut self, option: RouterOption, enabled: bool) {
    match option {
      RouterOption::AllowCaseInsensitiveLookup if enabled =>
        self
          .routes
          .enable_case_insensitive()
          .expect("routes conflict under case-insensitive matching"),
      RouterOption::AllowCaseInsensitiveLookup =>
        self.routes.disable_case_insensitive(),
      RouterOption::AllowConcurrentModules =>
        self.modules.set_concurrent(enabled),
      RouterOption::RemoveExtraTrailingSlash
      | RouterOption::AddMissingTrailingSlash =>
        if enabled {
          self.trailing_slash_options.insert(option);
        } else {
          self.trailing_slash_options.remove(&option);
        },
    }
  }

  /// Specify a custom listener address.
  ///
  /// The default listener address is `"0.0.0.0"`.
  ///
  /// # Examples
  ///
  /// ```rust
  /// windmark::router::Router::new().set_listener_address("[::]"); 
  /// ```
  pub fn set_listener_address(
    &mut self,
    address: impl Into<String> + AsRef<str>,
  ) -> &mut Self {
    self.listener_address = address.into();

    self
  }
}

impl Default for Router {
  fn default() -> Self {
    Self {
      routes:                 Routes::default(),
      error_handler:          Arc::new(|_| {
        async {
          Response::not_found(
            "This capsule has not implemented an error handler...",
          )
        }
      }),
      tls:                    TlsConfiguration::default(),
      headers:                Arc::new(Mutex::new(vec![])),
      footers:                Arc::new(Mutex::new(vec![])),
      pre_route_callback:     Arc::new((|_| {}) as fn(&HookContext)),
      post_route_callback:    Arc::new(
        (|_, _: &mut Response| {}) as fn(&HookContext, &mut Response),
      ),
      character_set:          "utf-8".to_string(),
      languages:              vec!["en".to_string()],
      port:                   1965,
      modules:                ModuleRegistry::default(),
      trailing_slash_options: HashSet::new(),
      listener_address:       "0.0.0.0".to_string(),
      connection_limits:      ConnectionLimits::default(),
    }
  }
}

#[cfg(test)]
mod tests;
