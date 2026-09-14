//! litesvm fixtures shared between Marinade repos. Dev-dependency only.
//!
//! Three items, none of them aware of any particular program: a stake account
//! ([`write_stake_account`]), the clock epoch ([`set_clock_epoch`]), and a
//! populated `StakeHistory` ([`populate_stake_history`]). They are here because
//! `litesvm` hands you raw account bytes and settable sysvars, and nothing
//! upstream assembles those three into fixtures.

pub mod clock;
pub mod stake;
pub mod stake_history;

pub use crate::clock::set_clock_epoch;
pub use crate::stake::{NEVER, StakeFixture, write_stake_account};
pub use crate::stake_history::populate_stake_history;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
