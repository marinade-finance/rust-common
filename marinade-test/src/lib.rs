//! Test fixtures shared between Marinade repos. Dev-dependency only.
//!
//! One item: a Redis container that resolves its published port even under
//! podman, where testcontainers-rs cannot. That workaround, not the two-line
//! container start, is what this crate is for.

pub mod containers;

pub use crate::containers::start_redis;

#[cfg(test)]
mod containers_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
