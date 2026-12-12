# Tests

`just test` runs the workspace tests twice, first without automatic MIME
detection and then with it. To run either configuration, use Cargo.

```sh
cargo test --workspace
cargo test --workspace --all-features
```

Run `just fmt` to format the workspace and the separate test crate in
[`consumer/`](./consumer/).

## Consumer Compatibility

[`consumer.rs`](./consumer.rs) runs valid programs and checks the compiler
errors for invalid ones. For example, the compiler must reject
[`Response::binary_success_auto`](./consumer/src/bin/automatic_mime_disabled.rs)
when the crate disables `auto-deduce-mime`.
