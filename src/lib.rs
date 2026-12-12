#![deny(
  clippy::all,
  clippy::nursery,
  clippy::pedantic,
  future_incompatible,
  nonstandard_style,
  rust_2018_idioms,
  unsafe_code,
  unused,
  warnings
)]
#![doc = include_str!("../README.md")]

pub mod context;
pub mod handler;
pub mod module;
pub mod prelude;
pub mod response;
pub mod router;
pub mod router_option;

pub use tokio::main;
