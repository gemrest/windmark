use super::{
  connection_limits::{with_timeout, ConnectionLimits},
  modules::{HookPhase, ModuleRegistry},
  request::read_request,
  response_encoding::{encode_response, render_footer, render_header},
  routes::Routes,
  tls::TlsStream,
  Partials,
};
use crate::{
  context::{ErrorContext, HookContext, RouteContext},
  handler::{ErrorResponse, PostRouteHook, PreRouteHook},
  response::Response,
};
use std::{io, sync::Arc};
use tokio::io::AsyncWriteExt;

#[derive(Clone)]
pub struct RequestHandler {
  pub routes:                    Routes,
  pub error_handler:             Arc<dyn ErrorResponse>,
  pub pre_route_callback:        Arc<dyn PreRouteHook>,
  pub post_route_callback:       Arc<dyn PostRouteHook>,
  pub character_set:             String,
  pub comma_separated_languages: String,
  pub modules:                   Arc<ModuleRegistry>,
  pub connection_limits:         ConnectionLimits,
}

impl RequestHandler {
  pub(super) async fn handle(
    &self,
    stream: &mut TlsStream,
    partials: &Partials,
  ) -> io::Result<()> {
    let url = match read_request(stream, self.connection_limits.request_timeout)
      .await
    {
      Ok(Some(url)) => url,
      Ok(None) => return Ok(()),
      Err(error) if error.kind() == io::ErrorKind::InvalidData => {
        let response = format!(
          "59 The server (Windmark) received a bad request: {error}\r\n"
        );

        return self.write(stream, &[response.into_bytes()]).await;
      }
      Err(error) => return Err(error),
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
      let header = render_header(&partials.headers, &route_context);
      let footer = render_footer(&partials.footers, &route_context);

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
      &self.comma_separated_languages,
      &header,
      &footer,
    );

    self.write(stream, &response).await
  }

  async fn write(
    &self,
    stream: &mut TlsStream,
    chunks: &[Vec<u8>],
  ) -> io::Result<()> {
    with_timeout(self.connection_limits.write_timeout, async {
      for chunk in chunks {
        stream.write_all(chunk).await?;
      }

      Ok(())
    })
    .await?
  }
}

impl Default for RequestHandler {
  fn default() -> Self {
    Self {
      routes:                    Routes::default(),
      error_handler:             Arc::new(|_| {
        async {
          Response::not_found(
            "This capsule has not implemented an error handler...",
          )
        }
      }),
      pre_route_callback:        Arc::new((|_| {}) as fn(&HookContext)),
      post_route_callback:       Arc::new(
        (|_, _: &mut Response| {}) as fn(&HookContext, &mut Response),
      ),
      character_set:             "utf-8".to_string(),
      comma_separated_languages: "en".to_string(),
      modules:                   Arc::default(),
      connection_limits:         ConnectionLimits::default(),
    }
  }
}
