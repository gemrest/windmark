//! `cargo run --example certificate`

use windmark::response::Response;

#[windmark::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
  windmark::router::Router::new()
    .set_private_key_file("windmark_private.pem")
    .set_certificate_file("windmark_public.pem")
    .mount("/secret", |context| {
      let Some(certificate) = context.certificate else {
        return Response::client_certificate_required(
          "Present a client certificate.",
        );
      };
      let public_key = certificate
        .public_key()
        .and_then(|key| key.public_key_to_pem());

      match public_key {
        Ok(bytes) => Response::binary_success(bytes, "text/plain"),
        Err(_) =>
          Response::certificate_not_valid("Cannot read the public key."),
      }
    })
    .mount("/invalid", |_| {
      Response::certificate_not_valid("Your certificate is invalid.")
    })
    .run()
    .await
}
