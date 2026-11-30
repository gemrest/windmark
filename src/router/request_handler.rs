use super::{
  connection_limits::ConnectionLimits,
  modules::{HookPhase, ModuleRegistry},
  request::read_request,
  response_encoding::{encode_response, render_footer, render_header},
  routes::{resolve_lookup_path, Routes},
  Router,
};
use crate::{
  context::{ErrorContext, HookContext, RouteContext},
  handler::{ErrorResponse, Partial, PostRouteHook, PreRouteHook},
  router_option::RouterOption,
  runtime::{with_timeout, AsyncWriteExt, TlsStream},
};
use std::{collections::HashSet, error::Error, io::ErrorKind, sync::Arc};

/// A request handler is the snapshot of router configuration that a bound
/// server uses to answer each request.
pub struct RequestHandler {
  routes:                 Routes,
  error_handler:          Arc<dyn ErrorResponse>,
  headers:                Arc<[Arc<dyn Partial>]>,
  footers:                Arc<[Arc<dyn Partial>]>,
  pre_route_callback:     Arc<dyn PreRouteHook>,
  post_route_callback:    Arc<dyn PostRouteHook>,
  character_set:          String,
  languages_joined:       String,
  modules:                ModuleRegistry,
  trailing_slash_options: HashSet<RouterOption>,
  pub connection_limits:  ConnectionLimits,
}

impl RequestHandler {
  /// Capture `router`'s configuration. Module registrations stay shared with
  /// the router.
  ///
  /// # Panics
  ///
  /// This function panics if a partial registry lock has been poisoned.
  pub fn snapshot(router: &Router) -> Self {
    Self {
      routes:                 router.routes.clone(),
      error_handler:          router.error_handler.clone(),
      headers:                router
        .headers
        .lock()
        .expect("headers lock poisoned")
        .clone()
        .into(),
      footers:                router
        .footers
        .lock()
        .expect("footers lock poisoned")
        .clone()
        .into(),
      pre_route_callback:     router.pre_route_callback.clone(),
      post_route_callback:    router.post_route_callback.clone(),
      character_set:          router.character_set.clone(),
      languages_joined:       router.languages.join(","),
      modules:                router.modules.clone(),
      trailing_slash_options: router.trailing_slash_options.clone(),
      connection_limits:      router.connection_limits,
    }
  }

  pub async fn handle(
    &self,
    stream: &mut TlsStream,
  ) -> Result<(), Box<dyn Error>> {
    let url = match read_request(stream, self.connection_limits.request_timeout)
      .await
    {
      Ok(Some(url)) => url,
      Ok(None) => return Ok(()),
      Err(error) if error.kind() == ErrorKind::InvalidData => {
        let response = format!(
          "59 The server (Windmark) received a bad request: {error}\r\n"
        );

        return self.write(stream, response.as_bytes()).await;
      }
      Err(error) => return Err(error.into()),
    };
    let route_path = resolve_lookup_path(
      &self.trailing_slash_options,
      url.path(),
      |candidate| self.routes.contains(candidate),
    );
    let route = self.routes.at(&route_path);
    let peer_address = stream.get_ref().peer_addr().ok();
    let peer_certificate = stream.ssl().peer_certificate();
    let hook_context = HookContext {
      peer_address,
      url: url.clone(),
      parameters: route.as_ref().ok().map(|route| route.parameters.clone()),
      certificate: peer_certificate.clone(),
    };

    self.modules.run(&hook_context, HookPhase::PreRoute).await;
    self.pre_route_callback.call(&hook_context);

    let (mut content, header, footer) = if let Ok(route) = route {
      let route_context = RouteContext {
        peer_address,
        url,
        parameters: route.parameters,
        certificate: peer_certificate,
      };
      let header = render_header(&self.headers, &route_context);
      let footer = render_footer(&self.footers, &route_context);

      (route.value.call(route_context).await, header, footer)
    } else {
      let error_context = ErrorContext {
        peer_address,
        url,
        certificate: peer_certificate,
      };

      (
        self.error_handler.call(error_context).await,
        String::new(),
        String::new(),
      )
    };

    self.modules.run(&hook_context, HookPhase::PostRoute).await;
    self.post_route_callback.call(&hook_context, &mut content);

    let response = encode_response(
      content,
      &self.character_set,
      &self.languages_joined,
      &header,
      &footer,
    );

    self.write(stream, &response).await
  }

  async fn write(
    &self,
    stream: &mut TlsStream,
    bytes: &[u8],
  ) -> Result<(), Box<dyn Error>> {
    with_timeout(
      self.connection_limits.write_timeout,
      stream.write_all(bytes),
    )
    .await??;

    Ok(())
  }
}
