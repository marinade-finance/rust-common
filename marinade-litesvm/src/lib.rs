//! litesvm fixtures shared between Marinade repos. Take it as a dev-dependency
//! only.
//!
//! There are three, and none of them knows about any particular program: a
//! stake account ([`write_stake_account`]), the clock epoch
//! ([`set_clock_epoch`]) and a populated `StakeHistory`
//! ([`populate_stake_history`]). `litesvm` gives you raw account bytes and
//! settable sysvars — the read-only accounts the runtime itself writes — and
//! nothing upstream assembles those into fixtures, so
//! these do.

pub mod clock;
pub mod stake;
pub mod stake_history;

pub use crate::clock::set_clock_epoch;
pub use crate::stake::{NEVER, StakeFixture, write_stake_account};
pub use crate::stake_history::populate_stake_history;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
