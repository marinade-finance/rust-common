//! The "common common" crate: what any Marinade repo can take whatever it is
//! pinned to.
//!
//! With no feature enabled this crate has **zero dependencies and names no
//! Solana type at any version** — a hard constraint, not an outcome. Solana
//! domain knowledge lives in `marinade-solana-utils` instead, even when it is a
//! plain integer that would compile here perfectly well.
//!
//! | feature | adds | unlocks |
//! |---|---|---|
//! | (none) | — | [`bps`], [`apply_bps`] |
//! | `json` | `serde`, `serde_json`, `thiserror` | `json_file` |
//! | `redact` | `regex`, `serde` | `redact` |

mod bps;
#[cfg(feature = "json")]
pub mod json_file;
#[cfg(feature = "redact")]
pub mod redact;

pub use crate::bps::{apply_bps, bps};

#[cfg(test)]
mod bps_test;
#[cfg(all(test, feature = "json"))]
mod json_file_test;
#[cfg(all(test, feature = "redact"))]
mod redact_test;

/// The README's Rust snippets are compiled by `cargo test --doc`, so one a
/// reader cannot paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
