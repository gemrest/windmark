use super::{request::parse_uri, routes::resolve_lookup_path, Router};
use crate::{
  response::Response,
  router_option::RouterOption::{
    self,
    AddMissingTrailingSlash,
    AllowCaseInsensitiveLookup,
    AllowConcurrentModules,
    RemoveExtraTrailingSlash,
  },
};
use matchit::Router as MatchRouter;
use std::{
  collections::HashSet,
  panic::{catch_unwind, AssertUnwindSafe},
};

fn resolve(
  options: &[RouterOption],
  request_path: &str,
  routes: &[&str],
) -> String {
  let mut matcher = MatchRouter::new();

  for route in routes {
    matcher.insert(*route, ()).unwrap();
  }

  let option_set = options.iter().copied().collect::<HashSet<_>>();

  resolve_lookup_path(&option_set, request_path, |candidate| {
    let lookup = if options.contains(&AllowCaseInsensitiveLookup) {
      candidate.to_ascii_lowercase()
    } else {
      candidate.to_owned()
    };

    matcher.at(&lookup).is_ok()
  })
}

#[test]
fn lookup_paths_without_fixes_are_returned_unchanged() {
  assert_eq!(resolve(&[], "/foo", &["/foo"]), "/foo");
  assert_eq!(resolve(&[], "/missing", &["/foo"]), "/missing");
  assert_eq!(resolve(&[], "/posts/42", &["/posts/{id}"]), "/posts/42");
  assert_eq!(
    resolve(&[AllowCaseInsensitiveLookup], "/FoO", &["/foo"]),
    "/FoO"
  );
}

#[test]
fn trailing_slash_fixes_apply_only_when_their_target_route_exists() {
  let remove_extra_trailing_slash = [RemoveExtraTrailingSlash];

  assert_eq!(
    resolve(&remove_extra_trailing_slash, "/foo/", &["/foo"]),
    "/foo"
  );
  assert_eq!(resolve(&remove_extra_trailing_slash, "/", &["/"]), "/");
  assert_eq!(
    resolve(&remove_extra_trailing_slash, "/foo/", &["/bar"]),
    "/foo/"
  );
  assert_eq!(
    resolve(&remove_extra_trailing_slash, "/foo/", &["/foo", "/foo/"]),
    "/foo/"
  );
  assert_eq!(
    resolve(&[AddMissingTrailingSlash], "/foo", &["/foo/"]),
    "/foo/"
  );
  assert_eq!(
    resolve(
      &[AllowCaseInsensitiveLookup, RemoveExtraTrailingSlash],
      "/Foo/",
      &["/foo"],
    ),
    "/Foo",
  );
}

#[test]
fn path_resolution_preserves_unicode_and_probe_order() {
  let options = [AllowCaseInsensitiveLookup, AddMissingTrailingSlash]
    .into_iter()
    .collect();
  let probes = std::cell::RefCell::new(Vec::new());
  let path = resolve_lookup_path(&options, "/Users/ÄLICE", |candidate| {
    probes.borrow_mut().push(candidate.to_owned());

    candidate == "/Users/ÄLICE/"
  });

  assert_eq!(path, "/Users/ÄLICE/");
  assert_eq!(*probes.borrow(), ["/Users/ÄLICE", "/Users/ÄLICE/"]);
}

#[test]
fn case_insensitive_routes_preserve_parameter_names_and_values() {
  let mut router = Router::new();

  router.mount("/Users/{Name}/Files/{*FilePath}", |_| {
    Response::success("file")
  });
  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router
    .routes
    .at("/uSeRs/ÄLICE/fIlEs/Photo%2FOne.PNG")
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

  let profile = router.routes.at("/users/ME").unwrap();
  let file = router.routes.at("/FILES/prefixREPORT.PDF").unwrap();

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
  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router.routes.at("/literal/{braces}/ÄLICE.gmi").unwrap();

  assert!(router.routes.contains("/TIME/12:30"));
  assert_eq!(matched.parameters.get("Name"), Some("ÄLICE"));
}

#[test]
fn case_insensitive_routes_restore_repeated_values_from_their_own_positions() {
  let mut router = Router::new();

  router.mount("/Same/{First}/{Second}", |_| Response::success("pair"));
  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router.routes.at("/same/SAME/SaMe").unwrap();

  assert_eq!(matched.parameters.get("First"), Some("SAME"));
  assert_eq!(matched.parameters.get("Second"), Some("SaMe"));
}

#[test]
fn case_insensitive_matching_can_be_disabled_reenabled_and_cloned() {
  let mut router = Router::new();

  router.mount("/Mixed/{Name}", |_| Response::success("mixed"));
  assert!(!router.routes.contains("/mixed/Alice"));
  router.add_options(&[AllowCaseInsensitiveLookup]);
  assert!(router.routes.contains("/mixed/Alice"));

  let cloned = router.clone();

  router.toggle_options(&[AllowCaseInsensitiveLookup]);
  assert!(!router.routes.contains("/mixed/Alice"));
  assert!(cloned.routes.contains("/mixed/Alice"));
  router.toggle_options(&[AllowCaseInsensitiveLookup]);
  assert!(router.routes.contains("/mixed/Alice"));
  router.remove_options(&[AllowCaseInsensitiveLookup]);
  assert!(!router.routes.contains("/mixed/Alice"));
  assert!(router.routes.contains("/Mixed/Alice"));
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
  assert!(router.routes.contains("/Foo"));
  assert!(router.routes.contains("/foo"));
  assert!(!router.routes.contains("/FOO"));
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

  let matched = router.routes.at("/USERS/Alice").unwrap();

  assert_eq!(matched.parameters.get("Name"), Some("Alice"));
  assert_eq!(matched.parameters.get("Other"), None);
  router.mount("/Other", |_| Response::success("other"));
  assert!(router.routes.contains("/OTHER"));
}

#[test]
fn trailing_slash_fixes_preserve_case_insensitive_parameters() {
  let mut router = Router::new();

  router.mount("/Users/{Name}/", |_| Response::success("user"));
  router.add_options(&[AllowCaseInsensitiveLookup, AddMissingTrailingSlash]);

  let path = resolve_lookup_path(
    &router.trailing_slash_options,
    "/uSeRs/Alice",
    |candidate| router.routes.contains(candidate),
  );
  let matched = router.routes.at(&path).unwrap();

  assert_eq!(path, "/uSeRs/Alice/");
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
    "gemini://localhost/café",
    "gemini:///",
    "/relative",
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
    let matched = router.routes.at(path).unwrap();

    assert_eq!(matched.parameters.get("Name"), Some("%41lice"));
    assert_eq!(matched.parameters.get("Rest"), Some("Photo%2fone.PNG"));
  }

  router.add_options(&[AllowCaseInsensitiveLookup]);

  let matched = router
    .routes
    .at("/CAF%c3%a9/%7EUSER/%41LiCe/Ä%2fOne")
    .unwrap();

  assert_eq!(matched.parameters.get("Name"), Some("%41LiCe"));
  assert_eq!(matched.parameters.get("Rest"), Some("Ä%2fOne"));
  router.remove_options(&[AllowCaseInsensitiveLookup]);
  assert!(router.routes.at("/CAF%C3%A9/~USER/Alice/file").is_err());
}

#[test]
fn equivalent_route_collisions_leave_registered_handlers_available() {
  let mut router = Router::new();

  router.mount("/%7euser", |_| Response::success("original"));

  let collision = catch_unwind(AssertUnwindSafe(|| {
    router.mount("/~user", |_| Response::success("replacement"));
  }));

  assert!(collision.is_err());
  assert!(router.routes.contains("/%7Euser"));
  router.mount("/encoded%2Fslash", |_| Response::success("encoded"));
  assert!(router.routes.contains("/encoded%2fslash"));
  assert!(!router.routes.contains("/encoded/slash"));
}

#[test]
fn bound_servers_can_be_spawned_onto_a_runtime() {
  fn spawnable<F>(_: F)
  where
    F: std::future::Future + Send + 'static,
    F::Output: Send + 'static,
  {
  }

  // Binding first handles setup errors on the caller's task; the server's
  // own future reports nothing, so it can move to any task.
  if let Some(server) = None::<super::Server> {
    spawnable(server.run());
  }
}
