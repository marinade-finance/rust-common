//! The genuinely band-specific Solana surface, for repos pinned to the **2.x**
//! majors (`solana-sdk` 2.2/2.3 and friends).
//!
//! One crate cannot depend on both Solana majors, which is the one mandatory
//! split in these crates; a consumer that spans them may depend on this crate
//! and `marinade-solana-3x` at once. Band-independent Solana knowledge — the
//! byte offsets these filters use, the rent constant, the minimum delegation —
//! lives in `marinade-solana-utils` and is shared by both.
//!
//! RPC retry, call timing and the read-through cache live only in
//! `marinade-solana-3x`.

pub mod filters;

pub use crate::filters::stake_by_authority_filters;

#[cfg(test)]
mod filters_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
