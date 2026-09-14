//! The genuinely band-specific Solana surface, for repos pinned to the **3.x**
//! majors (`solana-sdk` 3.0 and friends).
//!
//! One crate cannot depend on both Solana majors, which is the one mandatory
//! split in these crates; a consumer that spans them may depend on this crate
//! and `marinade-solana-2x` at once. Band-independent Solana knowledge — the
//! byte offsets these filters use, the rent constant, the minimum delegation —
//! lives in `marinade-solana-utils` and is shared by both.
//!
//! [`filters`] is character-identical to the 2x crate's copy. [`retry`] has no
//! 2x counterpart, and neither do `timing` and `cache`, which are behind the
//! non-default `rpc` feature because they wrap a live `RpcClient`.

pub mod filters;
pub mod retry;

#[cfg(feature = "rpc")]
pub mod cache;
#[cfg(feature = "rpc")]
pub mod timing;

pub use crate::filters::stake_by_authority_filters;

#[cfg(all(test, feature = "rpc"))]
mod cache_test;
#[cfg(test)]
mod filters_test;
#[cfg(test)]
mod retry_test;
#[cfg(all(test, feature = "rpc"))]
mod timing_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
