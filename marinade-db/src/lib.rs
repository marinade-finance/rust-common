//! The Postgres seam: connect over TLS and hand back both halves.
//!
//! One item, and it exists so `openssl` and its build-time C toolchain appear in
//! exactly the consumers that talk to Postgres. There is no connection pool (each
//! consumer holds one `Client` per process), no plaintext connect, and no
//! migration half — schema application is out-of-band.

pub mod connect;

pub use crate::connect::connect_tls;

#[cfg(test)]
mod connect_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
