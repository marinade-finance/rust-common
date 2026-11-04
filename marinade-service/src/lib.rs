//! Process lifecycle: how a service starts and how it ends, plus whether it
//! says it is healthy behind the `health` feature and who may call its operator
//! surface behind `auth`.
//!
//! Everything here gets installed once at startup and torn down at exit, and
//! all of it costs a consumer tokio and `tracing`, nothing more. Span export
//! lives a crate away in `marinade-apm`, because a CLI that came for
//! [`install_panic_exit_hook`] should not have to resolve that tree. The two
//! compose through the panic hook chain in either installation order.
//!
//! | feature | adds | unlocks |
//! |---|---|---|
//! | (default) | tokio, tracing | [`install_panic_exit_hook`], [`shutdown_signal`], [`try_join_spawned!`] |
//! | `health` | `dashmap`, `serde` | `health` |
//! | `auth` | `jsonwebtoken`, `serde` | `auth` |
//! | `axum` | `axum`, and `auth` | `auth_axum` |
//! | `ops` | `axum`, `metrics`, `metrics-exporter-prometheus`, and `health` | `ops` |
//!
//! The registry answers `/healthz` and `/readyz`, the platform's probe paths;
//! `ops` serves them with `/metrics` on one listener.

#[cfg(feature = "auth")]
pub mod auth;
#[cfg(feature = "axum")]
pub mod auth_axum;
#[cfg(feature = "health")]
pub mod health;
#[cfg(feature = "ops")]
pub mod ops;
pub mod panic_hook;
pub mod shutdown;
pub mod tasks;

pub use crate::panic_hook::install_panic_exit_hook;
pub use crate::shutdown::{second_signal, shutdown_signal};

// Re-exported so `try_join_spawned!` can name `tokio` and `anyhow` through
// `$crate`, which is what makes the macro work in a consumer that has neither
// in scope.
#[doc(hidden)]
pub use anyhow as __anyhow;
#[doc(hidden)]
pub use tokio as __tokio;

#[cfg(all(test, feature = "axum"))]
mod auth_axum_test;
#[cfg(all(test, feature = "auth"))]
mod auth_test;
#[cfg(all(test, feature = "health"))]
mod health_test;
#[cfg(all(test, feature = "ops"))]
mod ops_test;
#[cfg(test)]
mod panic_hook_test;
#[cfg(test)]
mod shutdown_test;
#[cfg(test)]
mod tasks_test;
#[cfg(all(test, feature = "health"))]
mod test_log;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
