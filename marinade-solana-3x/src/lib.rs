//! The band-specific Solana surface, for repos pinned to the 3.x majors
//! (`solana-sdk` 3.0 and the crates that go with it).
//!
//! This crate takes the 3.x band alone, so none of the Solana crates it brings
//! in belongs to the 2.x band. A consumer that spans the bands can depend on
//! this crate and `marinade-solana-2x` at the same time.
//! What does not depend on the band lives in `marinade-solana-utils` and is
//! shared: the byte offsets these filters use, the rent constant and the
//! minimum delegation.
//!
//! [`filters`] is character-identical to the 2x crate's copy. [`retry`] has no
//! 2x counterpart, and neither do `timing` and `cache`. Those two sit behind the
//! non-default `rpc` feature, because they wrap a live `RpcClient`. `keypair`
//! loads a signer from solana-keygen's JSON or its file, behind the non-default
//! `keypair` feature. `offchain_message` signs and parses spec off-chain
//! messages, v0 and v1, behind the non-default `offchain-message` feature.

pub mod filters;
pub mod retry;

#[cfg(feature = "rpc")]
pub mod cache;
#[cfg(feature = "keypair")]
pub mod keypair;
#[cfg(feature = "offchain-message")]
pub mod offchain_message;
#[cfg(feature = "rpc")]
pub mod timing;

pub use crate::filters::stake_by_authority_filters;

#[cfg(test)]
mod filters_test;
#[cfg(all(test, feature = "keypair"))]
mod keypair_test;
#[cfg(all(test, feature = "offchain-message"))]
mod offchain_message_test;
#[cfg(all(test, feature = "rpc"))]
mod timing_test;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
