//! Solana domain knowledge that is the same value or byte offset whatever
//! `solana-sdk` major a consumer is on.
//!
//! This is split from `marinade-utils` by domain, not by weight. Everything
//! here is a plain integer and this crate has no dependencies either. But a
//! repo doing basis-point arithmetic should not pick up stake-account byte
//! offsets on the way, and a crate called `utils` that knows the layout of a
//! `StakeStateV2` is not a common crate any more.
//!
//! # Where band-independence stops
//!
//! This works because the stake types resolve to one crate across the majors:
//! `solana-stake-program` 2.3, 3.0 and 3.1 all carry
//! `pub use solana_stake_interface::state::*;`. 1.17 does not. It re-exports
//! `solana_sdk::stake::state` instead. So band-independent here means across
//! the 2.x and 3.x bands, and it never covered the 1.17 and 1.18 repos.

pub mod stake_offset;

/// The rent-exempt reserve of a stake account, in lamports.
///
/// This is a hardcoded snapshot, not a read of the `Rent` sysvar, so it is only
/// right for as long as lamports-per-byte does not move.
///
/// An account holds this on top of whatever it delegates, so the reserve is
/// never the spendable part of a balance.
pub const STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS: u64 = 2_282_880;

/// The stake program's minimum delegation, in lamports.
///
/// It has been 1 SOL since the stake-program v5 minimum-delegation feature
/// activated, so it is feature-gated rather than fixed forever. Build against
/// it, but do not validate against it: a check that has to agree with the
/// cluster calls `getStakeMinimumDelegation`.
pub const STAKE_MINIMUM_DELEGATION_LAMPORTS: u64 = 1_000_000_000;

#[cfg(test)]
mod stake_offset_test;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
