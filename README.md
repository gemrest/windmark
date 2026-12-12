# Windmark

Windmark is a Rust framework for building [Gemini](https://geminiprotocol.net/)
servers with Tokio and OpenSSL.

[crates.io](https://crates.io/crates/windmark) ·
[API Docs](https://docs.rs/windmark) ·
[Examples](https://github.com/gemrest/windmark/tree/main/examples) ·
[Route Macros](https://github.com/gemrest/windmark/tree/main/rossweisse)

```rust
use windmark::prelude::{Response, Router};

let mut router = Router::new();

router.mount("/language/{language}", |context| {
  let language = context.parameters.get("language").unwrap();

  Response::success(format!("Your language of choice is {language}."))
});
```

Run the [full example](https://github.com/gemrest/windmark/blob/main/examples/parameters.rs)
from the repository root.

```sh
just gen-key  # First run only
just example parameters
```

Open `gemini://localhost/language/Rust` in a Gemini client.

<details>
<summary>Upgrading from 0.11</summary>

Windmark now requires Tokio. Remove `async-std`, `async-std-openssl`, and
`tokio-openssl` from Windmark's Cargo features. If you used async-std, run
`cargo add tokio@1` and replace `#[async_std::main]` with `#[windmark::main]`.

</details>

## License

Licensed under either of [Apache License, Version 2.0](https://github.com/gemrest/windmark/blob/main/LICENSE-APACHE) or
[MIT license](https://github.com/gemrest/windmark/blob/main/LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in this crate by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
