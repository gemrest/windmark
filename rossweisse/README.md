# Rossweisse

Rossweisse lets you define [Windmark](https://github.com/gemrest/windmark)
routes as associated functions on a struct. `#[route]` uses the function name
as the path. For example, `fn r#type` serves `/type`. `#[route(index)]` maps
the function to `/`.

Use `#[route]` or `#[rossweisse::route]`. If you import `route` as `page`,
put `#[rossweisse::router(route = page)]` on the `impl` block. Otherwise,
the router skips methods marked `#[page]`.

```rust
use rossweisse::route;
use windmark::response::Response;

#[rossweisse::router]
struct Router;

#[rossweisse::router]
impl Router {
  #[route(index)]
  pub fn index(_context: windmark::context::RouteContext) -> Response {
    Response::success("Hello, World!")
  }
}
```

Run the [full example](https://github.com/gemrest/windmark/blob/main/examples/struct_router.rs)
from the repository root.

```sh
just gen-key  # First run only
just example struct_router
```

Open `gemini://localhost/` in a Gemini client.

## License

Licensed under either of [Apache License, Version 2.0](https://github.com/gemrest/windmark/blob/main/LICENSE-APACHE) or
[MIT license](https://github.com/gemrest/windmark/blob/main/LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this crate by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
