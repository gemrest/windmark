use rossweisse::route as page;
use std::panic::{catch_unwind, AssertUnwindSafe};
use windmark::{context::RouteContext, response::Response};

#[rossweisse::router]
struct Capsule;

#[rossweisse::router(route = page)]
impl Capsule {
  #[rossweisse::route]
  fn r#type(_: RouteContext) -> Response { Response::success("type") }

  #[page(index)]
  fn home(_: RouteContext) -> Response { Response::success("home") }

  #[r#page]
  fn about(_: RouteContext) -> Response { Response::success("about") }

  #[inline]
  fn helper(_: RouteContext) -> Response { Response::success("helper") }
}

#[test]
fn canonical_and_aliased_routes_reserve_only_their_declared_paths() {
  let mut capsule = Capsule::new();

  capsule.router().mount("/helper", Capsule::helper);
  capsule.router().mount("/home", Capsule::home);

  for path in ["/type", "/", "/about"] {
    let collision = catch_unwind(AssertUnwindSafe(|| {
      capsule.router().mount(path, Capsule::helper);
    }))
    .unwrap_err();
    let message = collision.downcast_ref::<String>().unwrap();

    assert!(
      message.contains("failed to mount route"),
      "{path}: {message}"
    );
  }
}
