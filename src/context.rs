use openssl::x509::X509;
use url::Url;

mod parameters;

pub use parameters::Parameters;

#[derive(Clone)]
pub struct RouteContext {
  pub peer_address: Option<std::net::SocketAddr>,
  pub url:          Url,
  pub parameters:   Parameters,
  pub certificate:  Option<X509>,
}

#[derive(Clone)]
pub struct HookContext {
  pub peer_address: Option<std::net::SocketAddr>,
  pub url:          Url,
  pub parameters:   Option<Parameters>,
  pub certificate:  Option<X509>,
}

#[derive(Clone)]
pub struct ErrorContext {
  pub peer_address: Option<std::net::SocketAddr>,
  pub url:          Url,
  pub certificate:  Option<X509>,
}
