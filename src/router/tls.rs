use openssl::{
  pkey::PKey,
  ssl::{SslAcceptor, SslFiletype, SslMethod, SslVerifyMode, SslVersion},
  x509::X509,
};
use std::{error::Error, sync::Arc, time};

/// A PEM document is read from a file or supplied inline. Setting either form
/// replaces the other, so the last setter wins.
#[derive(Clone)]
pub enum PemSource {
  File(String),
  Inline(String),
}

impl Default for PemSource {
  fn default() -> Self { Self::File(String::new()) }
}

/// The router's TLS settings. A custom acceptor takes precedence over the
/// private key and certificate chain.
#[derive(Clone, Default)]
pub struct TlsConfiguration {
  pub private_key:       PemSource,
  pub certificate_chain: PemSource,
  pub custom_acceptor:   Option<Arc<SslAcceptor>>,
}

impl TlsConfiguration {
  /// Return the custom acceptor, or build one from the credentials.
  pub fn acceptor(&self) -> Result<Arc<SslAcceptor>, Box<dyn Error>> {
    match &self.custom_acceptor {
      Some(acceptor) => Ok(acceptor.clone()),
      None => Ok(Arc::new(self.build_acceptor()?)),
    }
  }

  /// Build an acceptor that requires TLS 1.2 or later and requests, but does
  /// not verify, client certificates.
  pub fn build_acceptor(&self) -> Result<SslAcceptor, Box<dyn Error>> {
    let mut builder = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls())?;

    builder.set_min_proto_version(Some(SslVersion::TLS1_2))?;

    match &self.certificate_chain {
      PemSource::Inline(content) => {
        let mut certificates =
          X509::stack_from_pem(content.as_bytes())?.into_iter();
        let leaf = certificates.next().ok_or_else(|| {
          std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the certificate chain is empty",
          )
        })?;

        builder.set_certificate(&leaf)?;

        for certificate in certificates {
          builder.add_extra_chain_cert(certificate)?;
        }
      }
      PemSource::File(file_name) =>
        builder.set_certificate_chain_file(file_name)?,
    }

    match &self.private_key {
      PemSource::Inline(content) =>
        builder.set_private_key(
          PKey::private_key_from_pem(content.as_bytes())?.as_ref(),
        )?,
      PemSource::File(file_name) =>
        builder.set_private_key_file(file_name, SslFiletype::PEM)?,
    }

    builder.check_private_key()?;
    builder.set_verify_callback(SslVerifyMode::PEER, |_, _| true);
    builder.set_session_id_context(
      time::SystemTime::now()
        .duration_since(time::UNIX_EPOCH)?
        .as_secs()
        .to_string()
        .as_bytes(),
    )?;

    Ok(builder.build())
  }
}
