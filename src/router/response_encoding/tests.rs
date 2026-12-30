use super::{encode_response, render_footer, status_line};
use crate::{
  context::{Parameters, RouteContext},
  handler::Partial,
  response::Response,
  router::Router,
};
use std::sync::{Arc, Mutex};

fn default_status_line(response: &Response) -> Result<String, &'static str> {
  let router = Router::default();

  status_line(
    response,
    &router.request_handler.character_set,
    &router.request_handler.comma_separated_languages,
  )
}

#[test]
fn status_lines_combine_response_metadata_with_router_defaults() {
  for (response, expected) in [
    (
      Response::success("hi"),
      "20 text/gemini; charset=utf-8; lang=en",
    ),
    (
      Response::success("hi").with_mime("text/plain").clone(),
      "20 text/plain; charset=utf-8; lang=en",
    ),
    (
      Response::success("hi").with_character_set("UTF-8").clone(),
      "20 text/gemini; charset=UTF-8; lang=en",
    ),
    (
      Response::success("hi")
        .with_mime("text/gemini; charset=\"utf-8\"; lang=fr")
        .clone(),
      "20 text/gemini; charset=utf-8; lang=fr",
    ),
    (
      Response::success("hi").with_languages(["en", "fr"]).clone(),
      "20 text/gemini; charset=utf-8; lang=\"en,fr\"",
    ),
    (
      Response::binary_success([0xFFu8], "image/png"),
      "20 image/png",
    ),
    (Response::new(21, ""), "20 application/octet-stream"),
    (Response::temporary_redirect("/elsewhere"), "30 /elsewhere"),
    (Response::new(40, "down\nfor maintenance"), "40 down"),
    (Response::input("Your name?"), "10 Your name?"),
  ] {
    assert_eq!(default_status_line(&response).as_deref(), Ok(expected));
  }
}

#[test]
fn footer_rendering_preserves_empty_values_and_callback_order() {
  let context = RouteContext {
    peer_address: None,
    url:          "gemini://localhost/footer".parse().unwrap(),
    parameters:   Parameters::default(),
    certificate:  None,
  };

  for values in [vec![], vec![""], vec!["", ""], vec!["a", "", "b\n"]] {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let partials: Vec<Arc<dyn Partial>> = values
      .iter()
      .enumerate()
      .map(|(index, value)| {
        let calls = calls.clone();
        let value = (*value).to_owned();

        Arc::new(move |context: &RouteContext| {
          assert_eq!(context.url.path(), "/footer");
          calls.lock().unwrap().push(index);
          value.clone()
        }) as Arc<dyn Partial>
      })
      .collect();

    assert_eq!(render_footer(&partials, &context), values.join("\n"));
    assert_eq!(
      *calls.lock().unwrap(),
      (0..values.len()).collect::<Vec<_>>()
    );
  }
}

#[test]
fn response_assembly_preserves_publicly_constructible_states() {
  for (status, expected_line, expected_body) in [
    (
      20,
      "20 text/gemini; charset=utf-8; lang=en",
      b"HEADERbody\nFOOTER\n".as_slice(),
    ),
    (21, "20 application/octet-stream", b"\x00\xff".as_slice()),
    (22, "20 application/octet-stream", b"\x00\xff".as_slice()),
    (40, "40 body", b"".as_slice()),
  ] {
    let mut response = Response::new(status, "body");

    if let Some(bytes) = response.binary_content_mut() {
      *bytes = vec![0, 0xff];
    }

    let status_line = default_status_line(&response).unwrap();
    let expected = [expected_line.as_bytes(), b"\r\n", expected_body].concat();

    assert_eq!(status_line, expected_line);
    assert_eq!(
      response.clone().serialize_body("HEADER", "FOOTER"),
      expected_body
    );
    assert_eq!(
      encode_response(response, "utf-8", "en", "HEADER", "FOOTER").concat(),
      expected
    );
  }

  for status in [21, 22] {
    let response = Response::new(status, "ignored");

    assert_eq!(response.clone().serialize_body("HEADER", "FOOTER"), b"");
    assert_eq!(
      encode_response(response, "utf-8", "en", "HEADER", "FOOTER").concat(),
      b"20 application/octet-stream\r\n"
    );
  }
}

#[test]
fn response_headers_reject_invalid_statuses_and_metadata() {
  for response in [
    Response::new(-1, "message"),
    Response::new(23, "message"),
    Response::new(99, "message"),
    Response::input(""),
    Response::temporary_redirect(""),
    Response::temporary_redirect("/hello world"),
    Response::temporary_redirect("/%XX"),
    Response::temporary_redirect("/[path]"),
    Response::temporary_redirect("/#one#two"),
    Response::bad_request("one\rtwo"),
    Response::bad_request("one\u{0085}two"),
    Response::binary_success([], "text/plain\r\ninjected"),
    Response::binary_success([], "invalid media type"),
  ] {
    assert!(
      default_status_line(&response).is_err(),
      "{} {:?}",
      response.status(),
      response.content()
    );
  }

  assert_eq!(
    default_status_line(&Response::temporary_failure("")).unwrap(),
    "40"
  );
  assert_eq!(
    default_status_line(&Response::temporary_redirect("../page#part")).unwrap(),
    "30 ../page#part"
  );
  assert_eq!(
    default_status_line(&Response::temporary_redirect("https://example.com/"))
      .unwrap(),
    "30 https://example.com/"
  );
}

#[test]
fn response_languages_support_private_tags_and_omission() {
  let mut response = Response::success("hello");

  response.with_languages(["x-private", "zh-Hans-CN"]);
  assert_eq!(
    default_status_line(&response).unwrap(),
    "20 text/gemini; charset=utf-8; lang=\"x-private,zh-Hans-CN\""
  );
  response.with_languages(Vec::<String>::new());
  assert_eq!(
    default_status_line(&response).unwrap(),
    "20 text/gemini; charset=utf-8"
  );
  response.with_languages(["en;injected=value"]);
  assert!(default_status_line(&response).is_err());
}

#[test]
fn redirects_validate_the_first_path_segment_without_restricting_schemes() {
  for target in ["1:foo", ":foo", "a_b:foo", "1:foo/bar"] {
    assert!(
      default_status_line(&Response::temporary_redirect(target)).is_err(),
      "{target}"
    );
  }

  for target in [
    "./1:foo",
    "../page",
    "/1:foo",
    "?query:part",
    "#part",
    "mailto:user@example.com",
  ] {
    assert!(
      default_status_line(&Response::temporary_redirect(target)).is_ok(),
      "{target}"
    );
  }
}

#[test]
fn redirects_validate_authorities_without_normalizing_the_target() {
  for target in [
    "gemini://a@b@c/",
    "//a@b@c/",
    "//user[name]@example.com/",
    "//example.com:port/",
    "//example.com:12:34/",
    "//example[host]/",
    "//[::1]suffix/",
    "//[::1]:port/",
    "//[invalid]/",
    "//[v1.]/",
    "//[v1.a@b]/",
  ] {
    assert!(
      default_status_line(&Response::temporary_redirect(target)).is_err(),
      "{target}"
    );
  }

  for target in [
    "https://user:password@example.com:443/path",
    "//user%40name@example.com/",
    "//[::1]:1965/",
    "//[v1.example:address]/",
    "//example.com:/",
    "//example.com:99999/",
    "file:///path",
    "//example.com/path@part?query@part#fragment@part",
  ] {
    assert_eq!(
      default_status_line(&Response::temporary_redirect(target)).unwrap(),
      format!("30 {target}")
    );
  }
}

#[test]
fn response_metadata_resolves_overrides_and_rejects_invalid_parameters() {
  let mut response = Response::success("body");

  response.with_mime("text/gemini; charset=iso-8859-1; lang=fr; note=\"a b\"");
  response.with_character_set("utf-8");
  response.with_languages(["en", "de"]);

  let metadata = default_status_line(&response)
    .unwrap()
    .strip_prefix("20 ")
    .unwrap()
    .parse::<mime::Mime>()
    .unwrap();

  assert_eq!(
    metadata
      .params()
      .filter(|(name, _)| *name == mime::CHARSET)
      .count(),
    1
  );
  assert_eq!(metadata.get_param("charset").unwrap(), "utf-8");
  assert_eq!(metadata.get_param("lang").unwrap(), "en,de");
  assert_eq!(metadata.get_param("note").unwrap(), "a b");
  response.with_languages(Vec::<String>::new());
  assert!(!default_status_line(&response).unwrap().contains("lang="));

  for media_type in [
    "text/",
    "text/*",
    "*/*",
    "text/gemini; lang=bogus_tag",
    "text/gemini; lang=\"en,\"",
    "text/plain; charset=utf-8; CHARSET=utf-8",
    "text/plain; note=\"café\"",
  ] {
    assert!(
      default_status_line(&Response::binary_success([], media_type)).is_err(),
      "{media_type}"
    );
  }
}

#[test]
fn character_sets_describe_bytes_without_transcoding_them() {
  let mut response = Response::success("café");

  response.with_character_set("iso-8859-1");
  assert!(default_status_line(&response).is_err());
  response.with_character_set("utf-16");
  assert!(default_status_line(&response).is_err());

  let mut response =
    Response::binary_success([0x63, 0x61, 0x66, 0xe9], "text/plain");

  response.with_character_set("iso-8859-1");
  response.with_languages(["fr"]);
  assert_eq!(
    default_status_line(&response).unwrap(),
    "20 text/plain; charset=iso-8859-1; lang=fr"
  );
  assert_eq!(response.serialize_body("", ""), [0x63, 0x61, 0x66, 0xe9]);
}
