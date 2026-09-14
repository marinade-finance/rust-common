//! Solana domain knowledge that is **band-independent** — the same value or
//! byte offset whatever `solana-sdk` major a consumer is on.
//!
//! It is separated from `marinade-utils` by domain, not by dependency weight:
//! everything here is a plain integer and this crate too has no dependencies. A
//! repo doing basis-point arithmetic has no business acquiring stake-account
//! byte offsets, and a crate called `utils` that knows the layout of a
//! `StakeStateV2` has stopped being the common-common crate.
//!
//! # Band-independence has a boundary
//!
//! What makes a band-independent Solana crate possible is that the stake types
//! resolve to one crate across the majors: `solana-stake-program` 2.3, 3.0 and
//! 3.1 all carry `pub use solana_stake_interface::state::*;`. **1.17 does not**
//! — it re-exports `solana_sdk::stake::state` instead. So "band-independent"
//! means across the 2.x and 3.x bands; it never reached the 1.17/1.18 repos.

pub mod stake_offset;

/// The rent-exempt reserve of a stake account, in lamports.
///
/// A **snapshot value, not a live `Rent` sysvar read**: it is hardcoded, not
/// obtained from the sysvar, and is correct only while lamports-per-byte is
/// unchanged.
pub const STAKE_ACCOUNT_RENT_EXEMPT_LAMPORTS: u64 = 2_282_880;

/// The stake program's minimum delegation, in lamports.
///
/// 1 SOL since the stake-program v5 minimum-delegation feature activated: a
/// feature-gated value, not an eternal constant. It is the right number to
/// build against and the wrong one to validate against — a check that has to
/// match the cluster reads `getStakeMinimumDelegation` instead.
pub const STAKE_MINIMUM_DELEGATION_LAMPORTS: u64 = 1_000_000_000;

#[cfg(test)]
mod lib_test;
#[cfg(test)]
mod stake_offset_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
