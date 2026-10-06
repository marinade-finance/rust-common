//! The band-specific Solana surface, for repos pinned to the 2.x majors
//! (`solana-sdk` 2.2 and 2.3 and the crates that go with them).
//!
//! This crate takes the 2.x band alone, so none of the Solana crates it brings
//! in belongs to the 3.x band. A consumer that spans the bands can depend on
//! this crate and `marinade-solana-3x` at the same time.
//! What does not depend on the band lives in `marinade-solana-utils` and is
//! shared: the byte offsets these filters use, the rent constant and the
//! minimum delegation.
//!
//! RPC retry, call timing and the read-through cache are only in
//! `marinade-solana-3x`.

pub mod filters;

pub use crate::filters::stake_by_authority_filters;

#[cfg(test)]
mod filters_test;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
