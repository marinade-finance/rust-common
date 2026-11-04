//! Test fixtures shared between Marinade repos. Take it as a dev-dependency
//! only.
//!
//! A Redis container, and behind the `postgres` feature a Postgres that speaks only TLS, each
//! resolving its published port even under podman, where testcontainers-rs cannot. That
//! workaround is what the crate is for. Starting a container is two lines and would not need one.

pub mod containers;

#[cfg(feature = "postgres")]
pub use crate::containers::start_postgres_tls;
pub use crate::containers::start_redis;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
