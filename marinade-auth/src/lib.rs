//! Access JWT check for a service behind the Marinade auth service.
//!
//! [`Verifier::spawn`] checks the config and spawns the task that keeps the
//! issuer's JWK set current. [`Verifier::verify`] gives the `sub` of a valid
//! token. Behind the `axum` feature, the `Subject` extractor gates a handler.
//!
//! | feature | adds | unlocks |
//! |---|---|---|
//! | (default) | jsonwebtoken, reqwest with rustls, tokio | [`Verifier`], [`VerifierConfig`], [`VerifierTimings`] |
//! | `axum` | `axum` | `extract::{Subject, Unauthorized}` |

#[cfg(feature = "axum")]
pub mod extract;
pub mod verifier;

#[cfg(feature = "axum")]
pub use crate::extract::Subject;
#[cfg(feature = "axum")]
pub use crate::extract::Unauthorized;
pub use crate::verifier::Verifier;
pub use crate::verifier::VerifierConfig;
pub use crate::verifier::VerifierTimings;

#[cfg(all(test, feature = "axum"))]
mod extract_test;
#[cfg(test)]
mod test_tokens;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them. The snippet
/// uses the `axum` feature.
#[cfg(all(doctest, feature = "axum"))]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
