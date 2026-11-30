use super::{
  connection_limits::ConnectionLimits,
  modules::{HookPhase, ModuleRegistry},
  partials::PartialRegistry,
  request::read_request,
  response_encoding::{encode_response, render_footer, render_header},
  routes::Routes,
};
use crate::{
  context::{ErrorContext, HookContext, RouteContext},
  handler::{ErrorResponse, PostRouteHook, PreRouteHook},
  response::Response,
  runtime::{with_timeout, AsyncWriteExt, TlsStream},
};
use std::{error::Error, io::ErrorKind, sync::Arc};

/// A request handler holds everything a bound server captures from its router:
/// routes, handlers, partials, callbacks, response defaults, modules, and
/// connection limits. A router edits its handler; binding takes a snapshot.
#[derive(Clone)]
pub struct RequestHandler {
  pub routes:              Routes,
  pub error_handler:       Arc<dyn ErrorResponse>,
  pub headers:             PartialRegistry,
  pub footers:             PartialRegistry,
  pub pre_route_callback:  Arc<dyn PreRouteHook>,
  pub post_route_callback: Arc<dyn PostRouteHook>,
  pub character_set:       String,
  /// The default languages, comma-separated as the `lang` parameter wants.
  pub languages:           String,
  pub modules:             ModuleRegistry,
  pub connection_limits:   ConnectionLimits,
}

impl RequestHandler {
  /// Copy these settings for a server. Partials added afterwards stay with
  /// the router; module registrations remain shared.
  pub fn snapshot(&self) -> Self {
    Self {
      headers: self.headers.detached(),
      footers: self.footers.detached(),
      ..self.clone()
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
    let route = self.routes.resolve(url.path());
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
      let header = render_header(&self.headers.current(), &route_context);
      let footer = render_footer(&self.footers.current(), &route_context);

      (route.handler.call(route_context).await, header, footer)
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
      &self.languages,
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

impl Default for RequestHandler {
  fn default() -> Self {
    Self {
      routes:              Routes::default(),
      error_handler:       Arc::new(|_| {
        async {
          Response::not_found(
            "This capsule has not implemented an error handler...",
          )
        }
      }),
      headers:             PartialRegistry::default(),
      footers:             PartialRegistry::default(),
      pre_route_callback:  Arc::new((|_| {}) as fn(&HookContext)),
      post_route_callback: Arc::new(
        (|_, _: &mut Response| {}) as fn(&HookContext, &mut Response),
      ),
      character_set:       "utf-8".to_string(),
      languages:           "en".to_string(),
      modules:             ModuleRegistry::default(),
      connection_limits:   ConnectionLimits::default(),
    }
  }
}
