import? 'cargo.just'

set allow-duplicate-recipes := true

rustfmt-toolchain := "nightly-2026-05-25"
rust-toolchain := "1.88.0"

default:
  @just --list

fetch:
  curl https://raw.githubusercontent.com/Fuwn/justfiles/refs/heads/main/cargo.just > cargo.just

fmt:
  cargo +{{ rustfmt-toolchain }} fmt --all
  cargo +{{ rustfmt-toolchain }} fmt --manifest-path tests/consumer/Cargo.toml

check:
  cargo +{{ rust-toolchain }} check --workspace --all-features

clippy:
  cargo +{{ rust-toolchain }} clippy --workspace --all-targets --all-features -- -D warnings

test:
  cargo +{{ rust-toolchain }} test --workspace
  cargo +{{ rust-toolchain }} test --workspace --all-features

checkf: fmt check

checkfc: checkf clippy

docs:
  rustup run nightly cargo doc --open --no-deps

example example:
  cargo run --example {{ example }} --all-features

gen-key:
  @test ! -e windmark_private.pem && test ! -e windmark_public.pem || { echo "Move the existing certificate and key before generating a new pair." >&2; exit 1; }
  openssl req -new -subj /CN=localhost -x509 -newkey ec -pkeyopt \
    ec_paramgen_curve:prime256v1 -days 365 -nodes -out windmark_public.pem \
    -keyout windmark_private.pem -addext 'subjectAltName=DNS:localhost,IP:127.0.0.1'
