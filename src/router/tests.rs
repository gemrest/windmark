use super::{request::parse_uri, Router};
use crate::{
  context::RouteContext,
  response::Response,
  router_option::RouterOption::{
    self,
    AddMissingTrailingSlash,
    AllowCaseInsensitiveLookup,
    AllowConcurrentModules,
    RemoveExtraTrailingSlash,
  },
};
use std::panic::{catch_unwind, AssertUnwindSafe};

fn matched_pattern(
  options: &[RouterOption],
  request_path: &str,
  patterns: &[&str],
) -> Option<String> {
  let mut router = Router::new();

  for pattern in patterns {
    router.mount(*pattern, |_| Response::success(""));
  }

  router.add_options(options);

  let route_table = &router.request_handler.routes;
  let matched = route_table.resolve(request_path).ok()?;

  Some(matched.pattern.to_owned())
}

#[test]
fn paths_without_fixes_match_only_their_own_routes() {
  assert_eq!(
    matched_pattern(&[], "/foo", &["/foo"]).as_deref(),
    Some("/foo")
  );
  assert_eq!(matched_pattern(&[], "/missing", &["/foo"]), None);
  assert_eq!(
    matched_pattern(&[], "/posts/42", &["/posts/{id}"]).as_deref(),
    Some("/posts/{id}")
  );
  assert_eq!(
    matched_pattern(&[AllowCaseInsensitiveLookup], "/FoO", &["/foo"])
      .as_deref(),
    Some("/foo")
  );
}

#[test]
fn trailing_slash_fixes_apply_only_when_their_target_route_exists() {
  let remove_extra_trailing_slash = [RemoveExtraTrailingSlash];

  for (options, request_path, patterns, expected) in [
    (
      &remove_extra_trailing_slash[..],
      "/foo/",
      &["/foo"][..],
      Some("/foo"),
    ),
    (&remove_extra_trailing_slash, "/", &["/"], Some("/")),
    (&remove_extra_trailing_slash, "/foo/", &["/bar"], None),
    (
      &remove_extra_trailing_slash,
      "/foo/",
      &["/foo", "/foo/"],
      Some("/foo/"),
    ),
    (
      &[AddMissingTrailingSlash],
      "/foo",
      &["/foo/"],
      Some("/foo/"),
    ),
    (
      &[AllowCaseInsensitiveLookup, RemoveExtraTrailingSlash],
      "/Foo/",
      &["/foo"],
      Some("/foo"),
    ),
    (
      &[AllowCaseInsensitiveLookup, AddMissingTrailingSlash],
      "/Users/ÄLICE",
      &["/Users/ÄLICE/"],
      Some("/Users/ÄLICE/"),
    ),
  ] {
    assert_eq!(
      matched_pattern(options, request_path, patterns).as_deref(),
      expected,
      "{request_path} with {options:?}",
    );
  }
}

#[test]
fn case_insensitive_routes_preserve_parameter_names_and_values() {
  let mut router = Router::new();

  router.mount("/Users/{Name}/Files/{*FilePath}", |_| {
    Response::success("file")
  });
  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router
    .request_handler
    .routes
    .resolve("/uSeRs/ÄLICE/fIlEs/Photo%2FOne.PNG")
    .unwrap();

  assert_eq!(matched.parameters.get("Name"), Some("ÄLICE"));
  assert_eq!(matched.parameters.get("FilePath"), Some("Photo%2FOne.PNG"));
  assert_eq!(matched.parameters.get("name"), None);
}

#[test]
fn case_insensitive_routes_preserve_static_priority_and_inline_parameters() {
  let mut router = Router::new();

  router.add_options(&[AllowCaseInsensitiveLookup]);
  router.mount("/Users/{Name}", |_| Response::success("user"));
  router.mount("/Users/Me", |_| Response::success("profile"));
  router.mount("/Files/Prefix{Name}", |_| Response::success("file"));

  let profile = router.request_handler.routes.resolve("/users/ME").unwrap();
  let file = router
    .request_handler
    .routes
    .resolve("/FILES/prefixREPORT.PDF")
    .unwrap();

  assert!(profile.parameters.is_empty());
  assert_eq!(file.parameters.get("Name"), Some("REPORT.PDF"));
}

#[test]
fn legacy_parameter_syntax_is_rejected_with_the_braced_form() {
  for (route, braced_route) in [
    ("/users/:name", "/users/{name}"),
    ("/files/*path", "/files/{*path}"),
    ("/:first/static/:second/", "/{first}/static/{second}/"),
  ] {
    let panic = catch_unwind(|| {
      Router::new().mount(route, |_| Response::success("legacy"));
    })
    .unwrap_err();
    let message = panic.downcast_ref::<String>().unwrap();

    assert!(
      message.contains(&format!("write `{braced_route}`")),
      "{message}"
    );
  }
}

#[test]
fn literal_colons_and_escaped_braces_mount_as_static_text() {
  let mut router = Router::new();

  router.mount("/time/12:30", |_| Response::success("time"));
  router.mount("/Literal/{{Braces}}/{Name}.GMI", |_| {
    Response::success("braces")
  });
  router.mount("/{{{Name}}}.GMI", |_| Response::success("wrapped"));
  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router
    .request_handler
    .routes
    .resolve("/literal/%7Bbraces%7D/ÄLICE.gmi")
    .unwrap();

  assert!(router.request_handler.routes.resolve("/TIME/12:30").is_ok());
  assert_eq!(matched.parameters.get("Name"), Some("ÄLICE"));

  let wrapped = router
    .request_handler
    .routes
    .resolve("/%7BValue%7D.gmi")
    .unwrap();

  assert_eq!(wrapped.parameters.get("Name"), Some("Value"));
}

#[test]
fn case_folding_preserves_parameter_names_with_escaped_closing_braces() {
  let mut router = Router::new();

  router.mount("/{Foo}}Bar}.GMI", |_| Response::success("file"));
  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router.request_handler.routes.resolve("/Value.gmi").unwrap();

  assert_eq!(matched.parameters.get("Foo}Bar"), Some("Value"));
}

#[test]
fn case_insensitive_routes_restore_repeated_values_from_their_own_positions() {
  let mut router = Router::new();

  router.mount("/Same/{First}/{Second}", |_| Response::success("pair"));
  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router
    .request_handler
    .routes
    .resolve("/same/SAME/SaMe")
    .unwrap();

  assert_eq!(matched.parameters.get("First"), Some("SAME"));
  assert_eq!(matched.parameters.get("Second"), Some("SaMe"));
}

#[test]
fn case_insensitive_matching_can_be_disabled_reenabled_and_cloned() {
  let mut router = Router::new();
  let resolves = |router: &Router, path: &str| {
    router.request_handler.routes.resolve(path).is_ok()
  };

  router.mount("/Mixed/{Name}", |_| Response::success("mixed"));
  assert!(!resolves(&router, "/mixed/Alice"));
  router.add_options(&[AllowCaseInsensitiveLookup]);
  assert!(resolves(&router, "/mixed/Alice"));

  let cloned = router.clone();

  router.toggle_options(&[AllowCaseInsensitiveLookup]);
  assert!(!resolves(&router, "/mixed/Alice"));
  assert!(resolves(&cloned, "/mixed/Alice"));
  router.toggle_options(&[AllowCaseInsensitiveLookup]);
  assert!(resolves(&router, "/mixed/Alice"));
  router.remove_options(&[AllowCaseInsensitiveLookup]);
  assert!(!resolves(&router, "/mixed/Alice"));
  assert!(resolves(&router, "/Mixed/Alice"));
}

#[test]
fn every_option_round_trips_through_add_toggle_and_remove() {
  for option in [
    RemoveExtraTrailingSlash,
    AddMissingTrailingSlash,
    AllowCaseInsensitiveLookup,
    AllowConcurrentModules,
  ] {
    let mut router = Router::new();

    assert!(!router.is_option_enabled(option), "{option:?}");
    router.add_options(&[option]);
    assert!(router.is_option_enabled(option), "{option:?}");
    router.toggle_options(&[option]);
    assert!(!router.is_option_enabled(option), "{option:?}");
    router.toggle_options(&[option]);
    assert!(router.is_option_enabled(option), "{option:?}");
    router.remove_options(&[option]);
    assert!(!router.is_option_enabled(option), "{option:?}");
  }
}

#[test]
fn enabling_case_insensitive_matching_rejects_existing_conflicts() {
  let mut router = Router::new();

  router.mount("/Foo", |_| Response::success("upper"));
  router.mount("/foo", |_| Response::success("lower"));

  let result = catch_unwind(AssertUnwindSafe(|| {
    router.add_options(&[AllowCaseInsensitiveLookup]);
  }));

  assert!(result.is_err());
  assert!(!router.is_option_enabled(AllowCaseInsensitiveLookup));
  assert!(router.request_handler.routes.resolve("/Foo").is_ok());
  assert!(router.request_handler.routes.resolve("/foo").is_ok());
  assert!(router.request_handler.routes.resolve("/FOO").is_err());
}

#[test]
fn mounting_case_conflicts_preserves_existing_routes() {
  let mut router = Router::new();

  router.add_options(&[AllowCaseInsensitiveLookup]);
  router.mount("/Users/{Name}", |_| Response::success("user"));

  let result = catch_unwind(AssertUnwindSafe(|| {
    router.mount("/users/{Other}", |_| Response::success("conflict"));
  }));

  assert!(result.is_err());

  let matched = router
    .request_handler
    .routes
    .resolve("/USERS/Alice")
    .unwrap();

  assert_eq!(matched.parameters.get("Name"), Some("Alice"));
  assert_eq!(matched.parameters.get("Other"), None);
  router.mount("/Other", |_| Response::success("other"));
  assert!(router.request_handler.routes.resolve("/OTHER").is_ok());
}

#[test]
fn trailing_slash_fixes_preserve_case_insensitive_parameters() {
  let mut router = Router::new();

  router.mount("/Users/{Name}/", |_| Response::success("user"));
  router.add_options(&[AllowCaseInsensitiveLookup, AddMissingTrailingSlash]);

  let matched = router
    .request_handler
    .routes
    .resolve("/uSeRs/Alice")
    .unwrap();

  assert_eq!(matched.parameters.get("Name"), Some("Alice"));
}

#[test]
fn request_uris_reject_forbidden_syntax_before_normalization() {
  for request in [
    "gemini://user@localhost/",
    "gemini://@localhost/",
    "gemini://localhost/#",
    "gemini://localhost/#fragment",
    "gemini://localhost/\t",
    "gemini://localhost/?hello world",
    "gemini://localhost/?%ZZ",
    "gemini://localhost/?%0",
    "gemini://localhost/?%",
    "gemini://localhost/[path]",
    "gemini://localhost/{path}",
    "gemini://localhost/café",
    "gemini:///",
    "/relative",
    "http:/user@example.org/",
  ] {
    assert!(parse_uri(request).is_err(), "{request}");
  }

  for request in [
    "gemini://localhost/",
    "gemini://localhost",
    "gemini://[::1]/",
    "gemini://localhost/?hello%20world",
    "gemini://localhost/caf%C3%A9",
    "gemini://localhost/%23%40%5B",
    "gopher://localhost/1/example",
    "https://localhost/",
    "mailto:user@example.com",
  ] {
    assert!(parse_uri(request).is_ok(), "{request}");
  }
}

#[test]
fn credentials_load_complete_chains_and_use_the_last_setter() {
  use openssl::{
    asn1::Asn1Time,
    ec::{EcGroup, EcKey},
    hash::MessageDigest,
    nid::Nid,
    pkey::PKey,
    x509::{X509NameBuilder, X509},
  };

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

  let certificate = certificate.build();
  let certificate_pem =
    String::from_utf8(certificate.to_pem().unwrap()).unwrap();
  let key_pem =
    String::from_utf8(key.private_key_to_pem_pkcs8().unwrap()).unwrap();
  let chain = certificate_pem.repeat(2);
  let directory = std::env::temp_dir().join(format!(
    "windmark-credentials-{}-{}",
    std::process::id(),
    std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap()
      .as_nanos(),
  ));

  std::fs::create_dir(&directory).unwrap();
  std::fs::write(directory.join("chain.pem"), &chain).unwrap();
  std::fs::write(directory.join("key.pem"), &key_pem).unwrap();

  let mut router = Router::new();

  router.set_certificate("invalid");
  router.set_private_key("invalid");
  router.set_certificate_file(directory.join("chain.pem").to_str().unwrap());
  router.set_private_key_file(directory.join("key.pem").to_str().unwrap());

  let acceptor = router.tls.build_acceptor().unwrap();

  assert_eq!(acceptor.context().extra_chain_certs().len(), 1);
  router.set_certificate_file("missing-certificate.pem");
  router.set_private_key_file("missing-key.pem");
  router.set_certificate(chain);
  router.set_private_key(key_pem);

  let acceptor = router.tls.build_acceptor().unwrap();

  assert_eq!(acceptor.context().extra_chain_certs().len(), 1);
  assert_eq!(
    acceptor.context().certificate().unwrap().to_der().unwrap(),
    certificate.to_der().unwrap(),
  );
  router.set_certificate("");
  assert!(router.tls.build_acceptor().is_err());
  std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn percent_equivalent_routes_preserve_original_captures_and_reserved_escapes() {
  let mut router = Router::new();

  router.mount("/caf%C3%A9/~user/{Name}/{*Rest}", |_| {
    Response::success("body")
  });

  for path in [
    "/caf%c3%a9/%7euser/%41lice/Photo%2fone.PNG",
    "/caf%C3%A9/~user/%41lice/Photo%2fone.PNG",
  ] {
    let matched = router.request_handler.routes.resolve(path).unwrap();

    assert_eq!(matched.parameters.get("Name"), Some("%41lice"));
    assert_eq!(matched.parameters.get("Rest"), Some("Photo%2fone.PNG"));
  }

  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router
    .request_handler
    .routes
    .resolve("/CAF%c3%a9/%7EUSER/%41LiCe/Ä%2fOne")
    .unwrap();

  assert_eq!(matched.parameters.get("Name"), Some("%41LiCe"));
  assert_eq!(matched.parameters.get("Rest"), Some("Ä%2fOne"));
  router.remove_options(&[AllowCaseInsensitiveLookup]);
  assert!(router
    .request_handler
    .routes
    .resolve("/CAF%C3%A9/~USER/Alice/file")
    .is_err());
}

#[tokio::test]
async fn equivalent_route_collisions_leave_registered_handlers_available() {
  let mut router = Router::new();

  router.mount("/%7euser", |_| Response::success("original"));

  let collision = catch_unwind(AssertUnwindSafe(|| {
    router.mount("/~user", |_| Response::success("replacement"));
  }));

  assert!(collision.is_err());

  let url = parse_uri("gemini://localhost/%7Euser").unwrap();
  let matched = router.request_handler.routes.resolve(url.path()).unwrap();
  let context = RouteContext {
    peer_address: None,
    url,
    parameters: matched.parameters,
    certificate: None,
  };
  let response = matched.handler.call(context).await;

  assert_eq!(response.content(), Some("original"));
  router.mount("/encoded%2Fslash", |_| Response::success("encoded"));
  assert!(router
    .request_handler
    .routes
    .resolve("/encoded%2fslash")
    .is_ok());
  assert!(router
    .request_handler
    .routes
    .resolve("/encoded/slash")
    .is_err());
}

#[test]
fn bound_servers_can_be_spawned_onto_a_runtime() {
  let _ = |server: super::Server| tokio::spawn(server.run());
}

#[test]
fn failed_case_insensitive_mounts_leave_existing_routes_matching() {
  let mut router = Router::new();

  router.add_options(&[AllowCaseInsensitiveLookup]);
  router.mount("/{section}/{page}", |_| Response::success("page"));
  router.mount("/a", |_| Response::success("a"));
  router.mount("/A/a{x}", |_| Response::success("ax"));

  let conflict = catch_unwind(AssertUnwindSafe(|| {
    router.mount("/{name}.A/b", |_| Response::success("conflict"));
  }));

  assert!(conflict.is_err());

  let route_table = &router.request_handler.routes;
  let matched = route_table.resolve("/x.a/b").unwrap();

  assert_eq!(matched.pattern, "/{section}/{page}");
}

#[test]
fn invalid_mounts_leave_later_mounts_valid() {
  for (options, pattern) in [
    (&[][..], "/a{x}/a{y}/{z}a"),
    (&[AllowCaseInsensitiveLookup], "/A{x}/A{y}/{z}A"),
  ] {
    let mut router = Router::new();

    router.add_options(options);

    let invalid = catch_unwind(AssertUnwindSafe(|| {
      router.mount("/{x}a/{*rest}/{y}", |_| Response::success("invalid"));
    }));

    assert!(invalid.is_err());
    router.mount(pattern, |_| Response::success("valid"));

    let matched = router.request_handler.routes.resolve("/ab/ac/da").unwrap();

    assert_eq!(matched.parameters.get("z"), Some("d"));
  }
}
