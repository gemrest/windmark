# Examples

Run `just gen-key` once from the repository root. Start a server with
`just example simple_tokio` and open `gemini://localhost/` in a Gemini client.
Replace `simple_tokio` with any example below.

| Example | Path | What to expect |
| --- | --- | --- |
| [simple_tokio](./simple_tokio.rs) | `/` | The server replies `Hello, Tokio!` |
| [parameters](./parameters.rs) | `/name/Ada/Lovelace` | The route reads `Ada` and `Lovelace` as separate parameters. |
| [fix_path](./fix_path.rs) | `/CLOSE/` | Windmark ignores case and the trailing slash to match `/close`. |
| [query](./query.rs) | `/query?name=Ada+Lovelace` | The server decodes `+` as a space. |
| [input](./input.rs) | `/input`, `/sensitive` | Compare the name prompt with the password prompt. |
| [responses](./responses.rs) | `/redirect` | The server redirects you to `/test`. |
| [mime](./mime.rs) | `/mime` | The server sends `Hello!` as `text/plain`. |
| [binary](./binary.rs) | `/specific`, `/automatic` | Both routes send `LICENSE-MIT`. Only `/automatic` infers the MIME type. |
| [certificate](./certificate.rs) | `/secret` | Without a client certificate, you get status 60. With one, you get its public key. |
| [error_handler](./error_handler.rs) | `/missing` | The error handler prints the error count in the terminal. |
| [empty](./empty.rs) | `/` | With no routes, Windmark returns status 51. |
| [async](./async.rs) | `/clicks` | Each reload increments the counter. |
| [callbacks](./callbacks.rs) | `/` | A callback changes `Hello!` to `Hi!`. |
| [partial](./partial.rs) | `/` | A header and footer surround the greeting. |
| [default_logger](./default_logger.rs) | `/` | Windmark logs a message at startup. |
| [struct_router](./struct_router.rs) | `/` | Rossweisse maps `#[route(index)]` to the root path. |

If you use Cargo, run `cargo run --example NAME`. For `/automatic`, run
`cargo run --example binary --features auto-deduce-mime`.

## Modules

| Example | Path | How it works |
| --- | --- | --- |
| [stateless_module](./stateless_module.rs) | `/smiley` | `attach_stateless` calls a function that registers the route. |
| [stateful_module](./stateful_module.rs) | `/` | A `Module` counts visits across requests. |
| [async_stateful_module](./async_stateful_module.rs) | `/` | An `AsyncModule` counts visits with asynchronous hooks. |
