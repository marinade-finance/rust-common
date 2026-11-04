//! The Postgres seam: connect over TLS and hand back both halves.
//!
//! There is one item, and the crate exists so that `openssl` and its build-time
//! C toolchain turn up in exactly the consumers that talk to Postgres. It has no
//! connection pool, because each consumer holds one `Client` per process. It has
//! no plaintext connect, and no migrations either, since schema application
//! happens out of band. It has no reconnect: exit when the driver task ends.

pub mod connect;

pub use crate::connect::connect_tls;

#[cfg(test)]
mod connect_test;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
