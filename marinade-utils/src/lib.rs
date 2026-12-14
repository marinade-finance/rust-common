//! The common-common crate: what any Marinade repo can take, whatever it is
//! pinned to.
//!
//! With no feature enabled it has zero dependencies and names no Solana type at
//! any version. That is a constraint to hold, not something that happened to
//! come out that way, so Solana domain knowledge goes in
//! `marinade-solana-utils` even when it is a plain integer that would compile
//! here perfectly well.
//!
//! | feature | adds | unlocks |
//! |---|---|---|
//! | (none) | — | [`bps`], [`apply_bps`] |
//! | `json` | `serde`, `serde_json`, `thiserror` | `json_file` |
//! | `redact` | `regex`, `serde` | `redact` |
//! | `timefmt` | `jiff`, `serde` | `timefmt` |

mod bps;
#[cfg(feature = "json")]
pub mod json_file;
#[cfg(feature = "redact")]
pub mod redact;
#[cfg(feature = "timefmt")]
pub mod timefmt;

pub use crate::bps::{apply_bps, bps};

#[cfg(test)]
mod bps_test;
#[cfg(all(test, feature = "json"))]
mod json_file_test;
#[cfg(all(test, feature = "redact"))]
mod redact_test;
#[cfg(all(test, feature = "timefmt"))]
mod timefmt_test;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
